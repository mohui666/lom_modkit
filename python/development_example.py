"""Run with Python 3.10+ from an exported SDK. No game writes or C# execution."""
from pathlib import Path
import sys
from lom_modkit import CLI, Chapter, DevelopmentProject, End, Project


def main(editor, output):
    cli = CLI(editor)
    root = Path(output).resolve()
    root.mkdir(parents=True, exist_ok=False)
    blade = DevelopmentProject(
        key="rain_blade", name="听雨短剑", template="new_Melee", money=2,
        levels=[{"points": 5, "stats": [{"key": "dexterity", "delta": 1}]}, {"points": 10}],
        notify=True, unlock_text="获得听雨短剑图纸", enabled=True,
    )
    pill = DevelopmentProject(key="wind_pill", name="清风散", template="new_Medi", enabled=False)
    story = Chapter(id="main", title="习得图纸", nodes=[
        blade.unlock(id="learn"), pill.unlock(id="pill"), End(id="done"),
    ])
    project = Project(id="rain_example", name="开发项目示例", chapters=[story],
                      development_library=[blade, pill])
    cli.build(project, root / "project")
    cli.run("preflight", root / "project", "--profile", "release")
    cli.export(root / "project", root / "rain_example.lommod")
    print(cli.csharp_export("example.rain", root)["project"])


if __name__ == "__main__":
    if len(sys.argv) != 3:
        raise SystemExit("python development_example.py path/to/lom-editor.exe new-directory")
    main(*sys.argv[1:])
