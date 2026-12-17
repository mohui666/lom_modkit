"""Rebuild the author's aggregate index from a local installation (requires UnityPy)."""
import argparse
from collections import Counter, defaultdict
import json
from pathlib import Path
import re
from statistics import median
import sys

from vanilla_story_reader import resources, script_text, story_entries

ROOT = Path(__file__).resolve().parents[1]
SKILL = ROOT / "skills/lom-modkit-authoring"
sys.path.insert(0, str(SKILL / "scripts"))
from story_context import dialogue


def summary(lines):
    lengths = [len(re.sub(r"\{[^}]*\}|<[^>]*>|\r|\n", "", line)) for line in lines]
    return {"count": len(lines), "median": median(lengths) if lengths else None}


def build(game, build_id):
    names = json.loads((ROOT / "data/editor_data.json").read_text(encoding="utf-8"))
    names = {row["id"]: row["name"] for row in names["characters"]}
    texts = story_entries(game)
    environment, entries = resources(game)
    chapters = Counter()
    dialogs = defaultdict(list)
    by_actor = defaultdict(list)
    thinking = Counter()
    locations = defaultdict(Counter)
    speech, choices = set(), set()
    audio = Counter()
    for path, ptr in sorted(entries.items()):
        if not path.startswith("story/chinesetraditional/"):
            continue
        chapter = ptr.read().m_Name
        source = script_text(ptr)
        choices.update(re.findall(r"\bO_[A-Za-z0-9_-]+", source))
        turns = list(dialogue(source, texts))
        if chapter in chapters or len(turns) != source.count("GetStoryText("):
            raise ValueError(f"Unexpected script format or duplicate: {chapter}")
        chapters[chapter] = len(turns)
        for _, mode, actor, key, line in turns:
            speech.add(key)
            dialogs[mode].append(line)
            if actor != "narrative":
                locations[actor][chapter] += 1
                if mode == "think":
                    thinking[actor] += 1
                elif mode == "character":
                    by_actor[actor].append(line)
                else:
                    raise ValueError(f"Unexpected actor mode: {chapter} {key}")
        for call in ("PlayMusic", "PlaySound", "PlayEnvSound", "FadeOutMusic"):
            total = source.count(f"luamanager.{call}(")
            audio[call] += total
            if turns and not total:
                audio["speaking_chapters_without_" + call] += 1
    if not speech or choices != {k for k in texts if k.startswith("O_")} or speech & choices:
        raise ValueError("Check option and dialogue keys against the installed version")
    voices = {}
    for actor, counts in sorted(locations.items()):
        info = summary(by_actor[actor])
        voices[actor] = dict(name=names[actor], spoken=info["count"], median=info["median"],
                             think=thinking[actor], chapters=dict(sorted(counts.items())))
    # Never embed dialogue, language tables, script snippets or assets in the SDK.
    return dict(build=build_id, chapters=len(chapters), speaking_chapters=sum(map(bool, chapters.values())),
                entries=len(texts), unique_speech=len(speech),
                modes={k: summary(v) for k, v in sorted(dialogs.items())},
                options=summary([texts[k] for k in choices]),
                other=summary([texts[k] for k in texts.keys() - speech - choices]),
                audio=dict(sorted(audio.items())), voices=voices)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("game", type=Path)
    parser.add_argument("--build", required=True, help="Steam build ID")
    parser.add_argument("-o", type=Path, default=SKILL / "references/voices.json")
    args = parser.parse_args()
    output = build(args.game, args.build)
    voices = output.pop("voices")
    print(output, len(voices))
    # One record per actor keeps the index grep-friendly.
    lines = [json.dumps(output, ensure_ascii=False)[:-1] + ', "voices": {']
    for actor, row in voices.items():
        lines.append(json.dumps(actor) + ":" + json.dumps(row, ensure_ascii=False, separators=(",", ":")) + ",")
    lines[-1] = lines[-1].rstrip(",")
    args.o.parent.mkdir(parents=True, exist_ok=True)
    args.o.write_text("\n".join(lines + ["}}", ""]), encoding="utf-8", newline="\n")
