"""Read-only review of authored sound cues, including parallel and dialogue triggers."""
import argparse
from collections import Counter
import json
from pathlib import Path
import sys


def events(node, path):
    kind = node.get("type")
    if kind in ("music", "sound"):
        channel = "music" if kind == "music" else node.get("kind", "sound")
        yield channel, node.get("op", "play"), node.get("name", ""), path, node.get("start_delay", 0)
    if kind == "parallel":
        ordered = sorted(enumerate(node.get("actions", [])),
                         key=lambda pair: pair[1].get("start_delay", 0))
        for i, action in ordered:
            yield from events(action, f"{path}.actions[{i}]")
    if kind == "say":
        for i, cue in enumerate(node.get("cues", [])):
            if cue.get("type") == "sound":
                yield from events(cue, f"{path}.cues[{i}]@{cue.get('at')}")


def review(nodes, route=None):
    if route:
        lookup = {node["id"]: node for node in nodes}
        nodes = [lookup[key] for key in route]
    totals = Counter()
    timeline = []
    last = {}
    for i, node in enumerate(nodes):
        if not route and node["type"] in {"scene", "choice", "end", "custom_flag_check", "dice"}:
            last.clear()
        for channel, op, name, path, delay in events(node, node["id"]):
            item = dict(position=i + 1, path=path, channel=channel, op=op, name=name, delay=delay)
            # Match the editor's ambient track lifetime when music changes.
            if channel == "music" and "env" in last:
                if op == "stop" or (op == "play" and name.startswith("user:")
                                    and not last["env"][1].startswith("user:")):
                    last.pop("env")
            if op == "play" and name:
                totals[channel] += 1
                if channel == "sound":
                    key = (channel, name)
                    if key in last and i - last[key][0] <= 3:
                        item["review_after"] = last[key][1]
                    last[key] = (i, path)
                else:
                    if channel in last and last[channel][1] == name:
                        item["review_restart"] = last[channel][0]
                    last[channel] = (path, name)
            elif channel != "sound":
                last.pop(channel, None)
            timeline.append(item)
        if not route and node.get("goto"):
            last.clear()
    return {"order": "provided" if route else "source", "plays": dict(totals), "events": timeline}


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("story", type=Path, help="工程 story 目录下的一个章节 JSON")
    parser.add_argument("--route", nargs="+", help="实际走过的节点 ID 序列，可重复")
    parser.add_argument("--all", action="store_true", help="同时列出未标记的声音")
    args = parser.parse_args()
    try:
        story = json.loads(args.story.read_text(encoding="utf-8-sig"))
        result = review(story["nodes"], args.route)
        if not args.all:
            result["events"] = [e for e in result["events"]
                                if "review_after" in e or "review_restart" in e]
        print(json.dumps(result, ensure_ascii=False, indent=2))
    except (KeyError, OSError, ValueError, TypeError) as error:
        parser.error(f"请检查章节与步骤 ID，{error}")
