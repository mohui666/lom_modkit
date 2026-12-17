"""Find original speaking scenes offline. Read short local excerpts only on request."""
import argparse
import json
from pathlib import Path
import re
import subprocess
import sys
import tempfile


INDEX = Path(__file__).resolve().parents[1] / "references" / "voices.json"


def dialogue(source, texts):
    """Read literal calls in source order without executing any Lua."""
    mode = actor = None
    for number, line in enumerate(source.replace("\r", "").split("\n"), 1):
        line = line.strip()
        if line.startswith("setsaydialog("):
            mode = re.fullmatch(r"setsaydialog\(saydialogs\.(\w+)\)", line)
        elif line.startswith("setcharacter("):
            actor = re.match(r'setcharacter\((?:characters.Get\("([^"]+)"\)|narrative\))', line)
        elif line.startswith("say("):
            key = re.fullmatch(r'say\(luamanager.GetStoryText\("([^"]+)"\)\)', line)
            if not (mode and actor and key and key[1] in texts):
                raise ValueError(f"第 {number} 行发言格式改变或缺译文，请核对当前版本")
            yield number, mode[1], actor[1] or "narrative", key[1], texts[key[1]]
            mode = actor = None


def resolve(voices, name):
    if name in voices:
        return [name]
    ids = [key for key, row in voices.items() if row["name"] == name]
    if not ids:
        raise ValueError(f"未找到发言人 {name}，请查 schema catalog 或改用角色 ID")
    return ids


def candidates(voices, speakers):
    groups = []
    for name in speakers:
        ids = resolve(voices, name)
        counts = {}
        for actor in ids:
            for chapter, count in voices[actor]["chapters"].items():
                counts[chapter] = counts.get(chapter, 0) + count
        groups.append(counts)
    common = set.intersection(*(set(group) for group in groups))
    pairs = [(key, [group[key] for group in groups]) for key in common]
    return sorted(pairs, key=lambda row: (-min(row[1]), -sum(row[1]), row[0]))


def extract(editor, game, chapter):
    with tempfile.TemporaryDirectory() as directory:
        request = Path(directory) / "request.json"
        request.write_text(json.dumps({"game": str(game.resolve()), "target": chapter}), encoding="utf-8")
        run = subprocess.run([str(editor.resolve()), "--cli", "extract-story", str(request), "--json"],
                             encoding="utf-8", capture_output=True, timeout=90)
        if run.returncode:
            raise ValueError((run.stderr or run.stdout or "提取失败")[:500])
        data = json.loads(run.stdout)
        if not isinstance(data.get("source"), str) or not isinstance(data.get("translations"), dict):
            raise ValueError("编辑器未返回原版章节和译文，请检查游戏目录与编辑器版本")
        return data


def cues(lines, start, end):
    """Selected local evidence between speeches, not a simulated execution path."""
    for number in range(start + 1, end):
        line = lines[number - 1].strip()
        if line.startswith(("if ", "if(", "else", "end", "goto ", "::", "return", "runblock(",
                            "stage.", "characters.Focus(", "characters.Facing(",
                            "luamanager.Play", "luamanager.FadeOut", "luamanager.SetNextScript",
                            "setcharacter(", "wait(")):
            yield number, line


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("actors", nargs="*", help="角色名或精确 ID，多人取同章交集")
    cli.add_argument("--limit", type=int, default=6)
    cli.add_argument("--editor", type=Path)
    cli.add_argument("--game", type=Path)
    cli.add_argument("--chapter")
    cli.add_argument("--term", help="字面匹配文本或文字编号")
    cli.add_argument("--around", type=int, default=2)
    cli.add_argument("--stage", action="store_true", help="列出相邻发言间的部分分支与演出调用")
    args = cli.parse_args()
    if args.limit < 1 or args.around < 0:
        cli.error("limit 须为正数，around 不得为负数")
    index = json.loads(INDEX.read_text(encoding="utf-8"))
    voices = index["voices"]
    if not args.chapter:
        if not args.actors or args.term or args.editor or args.game or args.stage:
            cli.error("离线查找请给角色名，查原文请指定 --chapter、--editor 和 --game")
        print(index["build"], "同章发言含内心独白，可能分属互斥路线。次数按输入人物顺序列出。")
        for name in args.actors:
            for key in resolve(voices, name):
                row = voices[key]
                print(key, row["name"], "对白", row["spoken"], "独白", row["think"],
                      "对白长度中位数", row["median"] if row["spoken"] else "无对白")
        found = candidates(voices, args.actors)
        for chapter, counts in found[:args.limit]:
            print(chapter, *counts)
        if not found:
            print("无同章发言记录，无法据此推断人物是否相识。")
        return
    if not args.editor or not args.game:
        cli.error("查询本机原文需要 --editor 和 --game")
    ids = {key for name in args.actors for key in resolve(voices, name)}
    data = extract(args.editor, args.game, args.chapter)
    rows = list(dialogue(data["source"], data["translations"]))
    lines = data["source"].replace("\r", "").split("\n")
    hits = [i for i, (_, _, actor, key, line) in enumerate(rows)
            if (not ids or actor in ids) and
            (not args.term or args.term in key or args.term in line)]
    print(args.chapter, "匹配", len(hits), "处。* 为命中。以下为脚本相邻发言，须另查分支条件和跳转。")
    printed = -1
    for i in hits[:args.limit]:
        for j in range(max(0, i - args.around), min(len(rows), i + args.around + 1)):
            if j <= printed:
                continue
            if j > printed + 1:
                print("…")
            number, mode, actor, key, line = rows[j]
            if args.stage:
                for num, cue in cues(lines, rows[j - 1][0] if j else 0, number):
                    print("  |", num, cue)
            print("*" if j in hits else " ", number, mode, actor, key, " ".join(line.splitlines()))
            printed = j


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    try:
        main()
    except (ValueError, OSError, subprocess.TimeoutExpired) as error:
        sys.exit(str(error))
