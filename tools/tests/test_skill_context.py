import json
from pathlib import Path
import sys
import unittest

SKILL = Path(__file__).resolve().parents[2] / "skills/lom-modkit-authoring"
sys.path.insert(0, str(SKILL / "scripts"))
from review_audio import review
from story_context import candidates, dialogue, resolve


class SkillContextTests(unittest.TestCase):
    def test_index_accounts_for_every_turn_and_entry(self):
        index = json.loads((SKILL / "references/voices.json").read_text(encoding="utf-8"))
        self.assertEqual(index["entries"], index["unique_speech"] + index["options"]["count"]
                         + index["other"]["count"])
        self.assertEqual(sum(row["count"] for row in index["modes"].values()), index["unique_speech"])
        for mode, field in (("character", "spoken"), ("think", "think")):
            self.assertEqual(sum(row[field] for row in index["voices"].values()), index["modes"][mode]["count"])
        for actor in index["voices"].values():
            self.assertEqual(sum(actor["chapters"].values()), actor["spoken"] + actor["think"])

    def test_intersection_and_aliases_keep_forms_separate(self):
        data = {"a": {"name": "甲", "chapters": {"solo": 100, "pair": 1}},
                "alt": {"name": "甲", "chapters": {"brief": 4, "pair": 3}},
                "b": {"name": "乙", "chapters": {"brief": 1, "pair": 2}}}
        self.assertEqual(candidates(data, ["甲", "乙"]), [("pair", [4, 2]), ("brief", [4, 1])])
        self.assertEqual(candidates(data, ["a", "乙"]), [("pair", [1, 2])])
        with self.assertRaises(ValueError):
            resolve(data, "丙")

    def test_dialogue_uses_actual_speaker_and_mode_never_previous_turn(self):
        call = 'say(luamanager.GetStoryText("D_test"))'
        source = 'setsaydialog(saydialogs.think)\r\r\nsetcharacter(characters.Get("a"))\r\r\n' + call
        texts = {"D_test": "心声"}
        self.assertEqual(list(dialogue(source, texts)), [(3, "think", "a", "D_test", "心声")])
        with self.assertRaises(ValueError):
            list(dialogue(source + "\n" + call, texts))
        with self.assertRaises(ValueError):
            list(dialogue(source, {}))

    def test_audio_route_uses_nested_cues_delays_and_music_reset(self):
        sound = {"type": "sound", "name": "bell"}
        music = {"type": "music", "name": "theme"}
        nodes = [dict(id="bg", **music), dict(id="s", **sound),
                 {"id": "talk", "type": "say", "cues": [dict(at=3, **sound)]},
                 {"id": "stop", "type": "music", "op": "fadeout"},
                 {"id": "p", "type": "parallel", "actions": [dict(start_delay=0.25, **sound), music]}]
        result = review(nodes, ["bg", "talk", "p"])
        self.assertEqual(result["plays"], {"sound": 2, "music": 2})
        self.assertEqual(result["events"][2]["review_restart"], "bg")
        self.assertEqual(result["events"][3]["review_after"], "talk.cues[0]@3")
        self.assertEqual(result["events"][3]["delay"], 0.25)
        self.assertNotIn("review_restart", review(nodes)["events"][-1])
        self.assertEqual(review(nodes, ["s", "s"])["events"][-1]["review_after"], "s")
        with self.assertRaises(KeyError):
            review(nodes, ["unknown"])

    def test_audio_compares_in_play_order_and_respects_ambient_stops(self):
        bell = {"type": "sound", "name": "bell"}
        group = {"type": "parallel", "id": "p", "actions": [dict(start_delay=1, **bell), bell]}
        result = review([group])
        self.assertEqual(result["events"][1]["review_after"], "p.actions[1]")
        for name, music, restart in [
            ("wind", {"op": "stop"}, False),
            ("wind", {"name": "user:theme"}, False),
            ("wind", {"name": "theme"}, True),
            ("user:wind", {"name": "user:theme"}, True),
        ]:
            env = {"type": "sound", "kind": "env", "name": name}
            nodes = [dict(id="a", **env), dict(id="m", type="music", **music), dict(id="b", **env)]
            result = review(nodes, ["a", "m", "b"])
            self.assertEqual("review_restart" in result["events"][-1], restart)
