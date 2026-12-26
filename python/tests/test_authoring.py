"""Integration: python python/tests/test_authoring.py PATH/TO/lomc.exe (or lom-editor.exe)."""
import importlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

EXECUTABLE = Path(sys.argv.pop(1)).resolve()
ROOT = Path(__file__).resolve().parents[2]


class AuthoringTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.temp = tempfile.TemporaryDirectory(prefix="lom-python-api-")
        cls.sdk = Path(cls.temp.name) / "sdk"
        cls.command = [str(EXECUTABLE)] + (["--cli"] if EXECUTABLE.stem == "lom-editor" else [])
        subprocess.run([*cls.command, "sdk", "-o", str(cls.sdk), "--json"], check=True, capture_output=True)
        sys.path.insert(0, str(cls.sdk))
        cls.api = importlib.import_module("lom_modkit")
        cls.cli = cls.api.CLI(EXECUTABLE)

    @classmethod
    def tearDownClass(cls):
        cls.temp.cleanup()

    def test_developer_roundtrip_merge_and_stale_preview(self):
        source = ROOT / "samples" / "custom-flags"
        self.assertTrue((self.sdk / "lom-modkit.vsix").is_file())
        self.assertIn("candidate_revision", (self.sdk / "developer_api.md").read_text(encoding="utf-8"))
        def edit(text):
            return [{"story": "main", "node": "intro", "path": "/text", "value": text}]
        original = self.cli.developer(source)["revision"]
        preview = self.cli.patch(source, edit("来自 Python"))
        self.assertFalse(preview["written"])
        self.assertEqual(preview["comparison"]["changes"][0]["path"], "/stories/main/nodes/intro/text")
        self.assertEqual(preview["revision"], original)
        with tempfile.TemporaryDirectory() as tmp:
            ours = Path(tmp) / "我的 工程"
            theirs = Path(tmp) / "其他工程"
            output = Path(tmp) / "合并结果"
            with self.assertRaises(ValueError):
                self.cli.patch(source, edit("缺少版本"), output=ours)
            with self.assertRaises(self.api.CLIError):
                self.cli.patch(source, edit("过期"), expected_revision="stale", output=ours)
            self.assertFalse(ours.exists())
            a = self.cli.patch(source, edit("来自 Python"), expected_revision=original, output=ours)
            self.assertEqual(a["output_revision"], preview["candidate_revision"])
            self.cli.patch(source, edit("另一份"), expected_revision=original, output=theirs)
            request = {"base": source, "other": theirs}
            first = self.cli.developer(ours, "merge", **request)
            conflicts = first["comparison"]["conflicts"]
            self.assertEqual(len(conflicts), 1)
            request["resolve"] = {conflicts[0]["path"]: "theirs"}
            reviewed = self.cli.developer(ours, "merge", **request)
            request.update(expected_revision=reviewed["revision"], output=output)
            with self.assertRaises(self.api.CLIError):
                self.cli.developer(ours, "merge", candidate_revision="outdated", **request)
            self.assertFalse(output.exists())
            written = self.cli.developer(ours, "merge", candidate_revision=reviewed["candidate_revision"], **request)
            self.assertEqual(written["output_revision"], self.cli.developer(theirs)["revision"])
            self.assertEqual([], self.cli.developer(output, "diff", other=theirs)["comparison"]["changes"])
            self.assertIn("cases", self.cli.developer(output, "checks")["plan"])
            self.assertEqual(original, self.cli.developer(source)["revision"])

    def test_editor_session_rejects_invalid_credentials_and_revisions(self):
        for info in ({"port": True}, {"port": 0, "token": "1"*32},
                     {"port": 5000, "host": "example.com", "token": "1"*32},
                     {"port": 5000, "token": "invalid"}):
            with self.assertRaises(ValueError):
                self.api.EditorSession(info)
        session = self.api.EditorSession(json.dumps({"port": 65534, "token": "a"*32}))
        with self.assertRaises(ValueError):
            session.propose([], revision=-1)
        with self.assertRaises(ValueError):
            session.propose([{"value": "字"*400000}], revision=0)

    @unittest.skipUnless(EXECUTABLE.stem == "lom-editor", "requires native editor operations")
    def test_editor_appearance(self):
        library = Path(self.temp.name) / "themes"
        out = Path(self.temp.name) / "lantern.lomtheme"
        self.assertIn("targets", self.cli.appearance("schema")["actions"])
        gif = ROOT / "samples/showcase3/assets/user/image/showcase.gif_lantern/lantern.gif"
        ops = [{"op": "add", "path": gif, "target": "preview", "opacity": 141}]
        result = self.cli.appearance("create", library=library, name="灯影", stickers=ops, apply=True)
        self.assertEqual(ops[0]["path"], gif)
        self.assertTrue(result["active"])
        self.assertEqual(result["id"], self.cli.appearance(library=library)["active"])
        self.cli.appearance("export", library=library, output=out)
        checked = self.cli.appearance("check", input=out)
        self.assertEqual(checked["theme"]["stickers"][0]["opacity"], 141)
        self.assertEqual(checked["theme"]["stickers"][0]["target"], "preview")

    def test_development_library_and_csharp_project(self):
        a = self.api
        entry = a.DevelopmentProject(key="rain", name="听雨剑", template="new_Melee", enabled=False,
                                     extension="rain.blade", args="double")
        story = a.Chapter(id="main", title="图纸", nodes=[entry.unlock(id="n"), a.End(id="end")])
        project = a.Project(id="rain", name="开发项目", chapters=[story], development_library=[entry])
        self.assertFalse(project.recipe["manifest"]["development_library"]["rain"]["enabled"])
        with self.assertRaises(ValueError):
            a.Project(id="rain", name="重复", chapters=[story], development_library=[entry, entry])
        with self.assertRaises(TypeError):
            a.Develop(key="rain")
        with self.assertRaises(TypeError):
            a.Develop(key="rain", library=True, name="冲突")
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            self.cli.build(project, root / "project")
            self.cli.export(root / "project", root / "rain.lommod")
            self.assertTrue(self.cli.run("inspect", root / "rain.lommod")["source_lua_match"])
            folder = Path(self.cli.csharp_export("rain.blade", root)["project"])
            self.assertIn("rain.blade", (folder / "Project.cs").read_text(encoding="utf8"))
            with self.assertRaises(a.CLIError):
                self.cli.csharp_export("rain.blade", root)
            with self.assertRaises(a.CLIError):
                self.cli.csharp_install("rain.blade", folder, root / "missing")

    def test_bad_constructor_parameters_fail_before_build(self):
        a = self.api
        for constructor, kwargs in [
            (a.Say, {"text": "hello", "typo": 1}),
            (a.Say, {}),
            (a.Say, {"text": "hello", "mode": "wrong"}),
            (a.Wait, {"seconds": True}),
            (a.Wait, {"seconds": float("nan")}),
            (a.Show, {"character": "player", "position": "M", "fadeDuration": "1"}),
        ]:
            with self.subTest(constructor=constructor.__name__, kwargs=kwargs):
                with self.assertRaises((TypeError, ValueError)):
                    constructor(**kwargs)
        with self.assertRaises(ValueError):
            a.Chapter(id="main", title="重复", nodes=[a.End(id="s"), a.End(id="s")])
        with self.assertRaises(ValueError):
            a.Chapter(id="main", title="无入口", nodes=[a.End(id="s")], start="missing")
        self.assertEqual(a.Move(character="player", from_="M", to="R").to_dict()["from"], "M")

    def test_every_compiler_node_has_a_constructor(self):
        schema = self.cli.run("schema", "nodes")
        self.assertEqual(set(schema["nodes"]), set(self.api.NODE_TYPES))
        kinds = set()
        for file in (ROOT / "samples/showcase3/story").glob("*.json"):
            story = json.loads(file.read_text(encoding="utf-8"))
            for node in story["nodes"]:
                self.assertEqual(self.api.Node.from_dict(node).to_dict(), node)
                kinds.add(node["type"])
        self.assertEqual(set(schema["nodes"]), kinds)

    def test_letter_choice_and_custom_actor_survive_sdk_export(self):
        a = self.api
        png = ROOT / "samples/showcase3/assets/user/character/showcase.lin_deng/normal.png"
        actor = dict(id="demo.lamp", name="林灯", main=png, portraits={"normal": png})
        lin = a.CharacterAsset(**actor, lover_id=9)
        for invalid in [8, 99, 9.5, True, None]:
            with self.assertRaises(ValueError):
                a.CharacterAsset(**actor, lover_id=invalid)
        with self.assertRaises(TypeError):
            a.CharacterAsset(**actor, extends="sister1", lover_id=9)
        with self.assertRaises(TypeError):
            a.Say(text="【当前称呼】", address=[])
        for invalid in ["echo_", "old", "echo_?", "echo_" + "a" * 60]:
            with self.assertRaises(ValueError):
                a.Option(text="送信", goto="reply", remember=invalid)
        ordinary = a.Option(text="请人转交", goto="reply")
        self.assertEqual(ordinary.to_dict(), {"text": "请人转交", "goto": "reply"})
        chapter = a.Chapter(id="main", title="送信", nodes=[
            a.Choice(id="letter", dialog="Options", options=[
                a.Option(text="替林灯送信", goto="reply", remember="echo_letter"), ordinary]),
            a.Say(id="reply", character=lin.ref, portrait="normal", text="【当前称呼】，听。",
                  address={"name": "来客", "fallback": "客官",
                           "rules": [{"choice": "echo_letter", "text": "恩公"}]},
                  cues=[{"type": "pause", "at": 7, "word": "听", "duration": 0.3}]),
            a.StatSet(id="heart", key="lover", value=9),
            a.End(id="done")])
        root = Path(self.temp.name) / "letter"
        self.cli.build(a.Project(id="letter", name="送信", chapters=[chapter], assets=[lin]), root)
        output = root.with_suffix(".lommod")
        self.cli.export(root, output)
        work = a.Project.open(self.cli, output)
        self.assertEqual(work.stories["main"]["nodes"], chapter.to_dict()["nodes"])
        self.assertEqual(work.manifest["min_host_version"], "1.7.0")

    def test_video_review_paths_resolve_before_writing_the_temporary_request(self):
        def read_request(command, path):
            return json.loads(Path(path).read_text(encoding="utf-8"))

        with patch.object(self.cli, "run", side_effect=read_request):
            movie = Path("成片/送信.mp4")
            req = self.cli.operation("video-seek", video=movie, seconds=1)
            self.assertEqual(req["video"], str(movie.resolve()))
            req = self.cli.render_video("work", "game", "next.mp4", reuse_from=str(movie))
            self.assertEqual(req["reuse_from"], str(movie.resolve()))

    def test_optional_staging_returns_existing_nodes_and_restores_explicit_placement(self):
        a = self.api
        ids = a.NodeIds(["show1", {"id": "show3"}])
        stage = a.Staging(ids)
        enter = stage.enter("player", "L", portrait="normal", facing="right", scale=90, wait_after=0.1)
        self.assertEqual(enter.id, "show2")
        enter.fields["position"] = "R"
        restored = stage.restore("player", moveDuration=0.2)
        self.assertEqual(restored.id, "show4")
        self.assertEqual(restored.fields["position"], "L")
        self.assertEqual(restored.fields["scale"], 90)
        self.assertNotIn("wait_after", restored.fields)
        together = stage.together(a.Shock(character="player", duration=0.1),
                                  a.Mood(enabled=True, character="player", icon="shock"))
        self.assertTrue(all("id" not in action for action in together.fields["actions"]))
        self.assertNotIn("wait_for_completion", a.Show(character="player", position="M").fields)
        for invalid in (
            lambda: stage.restore("missing"),
            lambda: stage.together(a.Say(text="不是并行动作"), a.Shock(character="player")),
            lambda: stage.together(a.Show(character="player", position="M", goto="end"), a.Shock(character="player")),
            lambda: stage.enter("player", "M", typo=True),
        ):
            with self.assertRaises((ValueError, TypeError)):
                invalid()
        chapter = a.Chapter(id="main", title="演出助手", nodes=[
            enter, restored, together, stage.exit("player"), a.End(id=ids("end"))])
        output = Path(self.temp.name) / "staging"
        self.cli.build(a.Project(id="sdk_staging", name="演出助手", chapters=[chapter]), output)
        package = Path(self.temp.name) / "staging.lommod"
        self.cli.export(output, package)
        reopened = self.cli.run("project-read", package)["project"]
        self.assertEqual(reopened["stories"]["main"]["nodes"], chapter.to_dict()["nodes"])

    def test_preview_asset_and_status_conveniences_forward_without_polling(self):
        with patch.object(self.cli, "operation", return_value={"ok": True}) as operation:
            self.cli.render_preview("work", "main", "s", "frame.png", width=720)
            operation.assert_called_with("render-preview", project="work", script="main", node="s", output="frame.png", width=720)
            self.cli.render_previews("work", [{"script": "main", "node": "s"}], "frames", height=720)
            operation.assert_called_with("render-previews", project="work", frames=[{"script": "main", "node": "s"}], output="frames", height=720)
            self.cli.render_video("work", "game", "story.mp4", scope="project", choices={"main/route": 1}, background=False)
            operation.assert_called_with("render-video", project="work", game="game", output="story.mp4", scope="project", choices={"main/route": 1}, background=False)
            self.cli.playtest_status("game", "request")
            operation.assert_called_with("playtest-status", game="game", request_id="request")
            self.cli.prepare_event_playtest("work", "visit", "event.lommod", entry_mode="predecessor", source_script="prologue")
            operation.assert_called_with("prepare-event-playtest", project="work", event_id="visit", output="event.lommod", entry_mode="predecessor", source_script="prologue")
            self.cli.playtest_event("work", "visit", "game", entry_mode="boundary", year=1, month=2, stage=3)
            operation.assert_called_with("playtest-event", project="work", event_id="visit", game="game", entry_mode="boundary", year=1, month=2, stage=3)
            self.cli.query_assets(kind="character", query="师兄")
            operation.assert_called_with("asset-query", kind="character", query="师兄")
        def read_request(command, path):
            request = json.loads(Path(path).read_text(encoding="utf-8"))
            for field in ("library", "cache_dir", "game"):
                self.assertTrue(Path(request[field]).is_absolute())
            return {"ok": True}
        with patch.object(self.cli, "run", side_effect=read_request):
            self.cli.query_assets(library="library", cache_dir="cache", game="game")

    def test_document_constructors_and_inline_assets(self):
        a = self.api
        with tempfile.TemporaryDirectory(prefix="lom-typed-documents-") as directory:
            root = Path(directory)
            png = next((ROOT / "samples/showcase3/assets").rglob("*.png"))
            art = a.ImageAsset(id="typed.picture", name="测试插图", main=png)
            chapter = a.Chapter(id="main", title="类型化配置", nodes=[
                a.Overlay(id="image", action="show", slot="picture", image=art.ref),
                a.Say(id="s", mode="narrative", text="开场"), a.End(id="e")],
                localization=a.Localization(translations=[a.Translation(locale="cht", texts={"s.text": "開場"})]))
            task = a.Task(id="visit", name="拜访", states=["active", "done"], initial="active")
            scenario = a.Scenario(entry_event="opening", tasks=[task], events=[
                a.Event(id="opening", name="开场", script="main", trigger="start",
                    outcomes={"completed": a.Outcome(tasks={"visit": "done"}, variables={"visits": a.VariableChange(op="add", value=1)})})])
            project = a.Project(id="typed_project", name="类型化工程", mode="sandbox", chapters=[chapter], scenario=scenario, assets=[art])
            self.cli.build(project, root / "project")
            self.cli.export(root / "project", root / "work.lommod")
            read = self.cli.run("project-read", root / "work.lommod")["project"]
            self.assertEqual(read["scenario"], scenario.to_dict())
            self.assertEqual(read["stories"]["main"]["localization"]["translations"]["cht"]["s.text"], "開場")
            with self.assertRaises(ValueError):
                a.Scenario(tasks=[task], events=[a.Event(id="x", name="x", script="main", trigger="auto", outcomes={"completed": a.Outcome(tasks={"visit": "missing"})})])
            with self.assertRaises(ValueError):
                a.VariableChange(op="add", value=True)
            with self.assertRaises(TypeError):
                a.ImageAsset(id="typed.picture", name="bad", main=png, typo=1)

    def test_story_entry_event_fields_follow_the_existing_original_chapter_contract(self):
        a = self.api
        params = dict(id="visit", name="入口", script="main", trigger="story_entry")
        event = a.Event(**params, target="chapter-1", from_="prologue_2")
        data = event.to_dict()
        self.assertEqual((data["target"], data["from"]), ("chapter-1", "prologue_2"))
        self.assertNotIn("from_", data)
        self.assertEqual(a.Event(**data).to_dict(), data)
        self.assertNotIn("from", a.Event(**params, target="a" * 64).to_dict())
        with self.assertRaises(TypeError):
            a.Event(**params, target="chapter", from_="one", **{"from": "two"})
        for field in ("target", "from_"):
            for invalid in ("", "../chapter", "MOD_other_main", "chapter.lua", "x" * 65, None, 7):
                kwargs = {"target": "chapter", "from_": "prologue", field: invalid}
                with self.subTest(field=field, value=invalid), self.assertRaises(ValueError):
                    a.Event(**params, **kwargs)
        with self.assertRaises(ValueError):
            a.Event(**params)
        with self.assertRaises(ValueError):
            a.Event(**params, target="chapter", position="Center")
        for trigger in ("start", "auto", "position"):
            legacy_params = {**params, "trigger": trigger}
            if trigger == "position":
                legacy_params["position"] = "Center"
            legacy = a.Event(**legacy_params).to_dict()
            self.assertNotIn("target", legacy)
            self.assertNotIn("from", legacy)
            self.assertEqual(a.Event(**legacy).to_dict(), legacy)
            for entry_fields in ({"target": "chapter"}, {"from_": "prologue"}, {"target": None}, {"from": None}):
                with self.subTest(trigger=trigger, fields=entry_fields), self.assertRaises(ValueError):
                    a.Event(**legacy_params, **entry_fields)

    def test_story_entry_event_survives_build_export_edit_and_reopen(self):
        a = self.api
        root = Path(self.temp.name) / "story-entry-event"
        event = a.Event(id="visit", name="章节入口", script="main", trigger="story_entry",
                        target="section_01_free_03", from_="section_01_free_start_02")
        scenario = a.Scenario(events=[event])
        chapter = a.Chapter(id="main", title="入口回归", nodes=[
            a.Say(id="s", mode="narrative", text="进入章节后演出。"), a.End(id="e")])
        project = a.Project(id="sdk_story_entry", name="SDK 章节入口", mode="addon",
                            chapters=[chapter], scenario=scenario)
        self.cli.build(project, root / "project")
        package = root / "work.lommod"
        self.cli.export(root / "project", package)
        original = package.read_bytes()
        read = self.cli.run("project-read", package)["project"]
        self.assertEqual(read["scenario"], scenario.to_dict())
        editable = a.Project.open(self.cli, package)
        identity = editable.manifest["campaign_id"]
        editable.stories["main"]["nodes"][0]["text"] = "保留入口条件的修改。"
        self.cli.build(editable, root / "edited")
        self.cli.export(root / "edited", root / "edited.lommod")
        reopened = self.cli.run("project-read", root / "edited.lommod")["project"]
        self.assertEqual(reopened["scenario"], scenario.to_dict())
        self.assertEqual(reopened["manifest"]["campaign_id"], identity)
        self.assertEqual(reopened["stories"]["main"]["nodes"][0]["text"], "保留入口条件的修改。")
        self.assertEqual(package.read_bytes(), original)

    def test_python_example_generates_editable_project_and_package(self):
        output = Path(self.temp.name) / "example"
        env = {**os.environ, "PYTHONIOENCODING": "utf-8"}
        result = subprocess.run([sys.executable, str(self.sdk / "example.py"), str(EXECUTABLE), str(output)],
                                capture_output=True, encoding="utf-8", env=env)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        project = self.cli.run("project-read", output)["project"]
        self.assertEqual(project["stories"]["main"]["nodes"][0]["text"], "山雨初歇，远处传来钟声。")
        package = output.parent / "山门初见.lommod"
        self.cli.run("inspect", package)
        old = self.api.Project.open(self.cli, package)
        identity = old.manifest["campaign_id"]
        old.stories["main"]["nodes"][0]["text"] = "新的开场。"
        copied = output.parent / "copy"
        self.cli.build(old, copied)
        reopened = self.cli.run("project-read", copied)["project"]
        self.assertEqual(reopened["manifest"]["campaign_id"], identity)
        self.assertEqual(reopened["stories"]["main"]["nodes"][0]["text"], "新的开场。")

    def test_scenario_translation_assets_and_parallel(self):
        a = self.api
        with tempfile.TemporaryDirectory(prefix="lom-author-content-") as directory:
            root = Path(directory)
            png = next((ROOT / "samples/showcase3/assets").rglob("*.png"))
            metadata = root / "content.json"
            metadata.write_text(json.dumps({"schema": 1, "content_schema": 1, "id": "demo.bg",
                                           "name": "测试插图", "type": "image", "files": {"main": "bg.png"}}), encoding="utf-8")
            chapter = a.Chapter(id="main", title="事件", nodes=[
                a.Show(id="enter", character="player", position="M"),
                a.Parallel(id="p", actions=[a.Shock(character="player", duration=0.1).action(),
                                           a.Mood(enabled=True, character="player", icon="shock").action()]),
                a.Say(id="s", mode="narrative", text="事件开场。"),
                a.Overlay(id="picture", action="show", slot="test", image="user:demo.bg"),
                a.End(id="e"),
            ], localization={"default_locale": "chs", "translations": {"cht": {"s.text": "事件開場。"}}})
            project = a.Project(id="sdk_event", name="事件测试", mode="addon", chapters=[chapter],
                                assets={"assets/user/image/demo.bg/content.json": metadata,
                                        "assets/user/image/demo.bg/bg.png": png})
            project.recipe["scenario"] = {
                "schema": 1, "tasks": [{"id": "visit", "name": "到访", "initial": "active", "states": ["active", "done"]}],
                "events": [{"id": "opening", "name": "开场", "trigger": "position", "position": "Center",
                            "script": "main", "once": True, "when": {"all": []},
                            "outcomes": {"completed": {"variables": {}, "tasks": {"visit": "done"}}}}],
            }
            self.cli.build(project, root / "project")
            self.cli.export(root / "project", root / "work.lommod")
            read = self.cli.run("project-read", root / "work.lommod")
            self.assertIn("assets/user/image/demo.bg/bg.png", read["assets"])
            self.assertEqual(read["project"]["scenario"]["events"][0]["script"], "main")
            self.assertEqual(read["project"]["scenario"]["tasks"][0]["id"], "visit")
            self.assertEqual(self.cli.run("texts", root / "project/story/main.json")["texts"]["s.text"], "事件开场。")
            self.cli.run("compile", root / "project/story/main.json", "--locale", "cht", "-o", root / "main.lua")
            self.assertIn("s.text", read["project"]["stories"]["main"]["localization"]["translations"]["cht"])


if __name__ == "__main__":
    unittest.main(verbosity=2)
