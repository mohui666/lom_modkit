"""Refresh registered books and missing labels from a read-only game installation.

Maintainer dependencies: UnityPy and TypeTreeGeneratorAPI.
"""
import argparse
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
LANGUAGES = {"chs": "zh-cn", "cht": "zh-tw", "ja": "zh-tw", "ko": "kr"}


def registered_books(game):
    import UnityPy
    from UnityPy.helpers.TypeTreeGenerator import TypeTreeGenerator

    data = game / "Mortal_Data"
    assets = UnityPy.load(str(data / "globalgamemanagers.assets"))
    generator = TypeTreeGenerator(next(iter(assets.objects)).assets_file.unity_version)
    generator.load_local_game(str(game))
    assets.typetree_generator = generator

    def is_type(obj, name):
        if obj.type.name != "MonoBehaviour":
            return False
        script = obj.parse_monobehaviour_head().m_Script.deref_parse_as_object()
        return (script.m_Namespace, script.m_ClassName) == ("Mortal.Core", name)

    databases = [obj for obj in assets.objects if is_type(obj, "ItemDatabase")]
    if len(databases) != 1:
        raise ValueError("原版 ItemDatabase 缺失或不唯一")
    collection = databases[0].read()._books.deref()
    if not is_type(collection, "ItemDataCollection"):
        raise ValueError("ItemDatabase.Books 引用了未知集合")
    ids = set()
    for ref in collection.read()._list:
        book = ref.deref()
        if not is_type(book, "Book"):
            raise ValueError("秘籍集合包含非 Book 对象")
        key = book.read()._id
        if not key or key in ids:
            raise ValueError(f"秘籍编号为空或重复：{key!r}")
        ids.add(key)
    if not ids:
        raise ValueError("原版秘籍集合为空")

    tables = {}
    strings = UnityPy.load(str(data / "sharedassets0.assets"))
    for obj in strings.objects:
        if obj.type.name != "TextAsset" or not (obj.peek_name() or "").startswith("ItemBook_"):
            continue
        asset = obj.read()
        lang = asset.m_Name.removeprefix("ItemBook_")
        names = tables.setdefault(lang, {})
        for line in asset.m_Script.splitlines():
            full, _, name = line.partition("=")
            if full.startswith("Book/Name/") and name.strip():
                names[full.removeprefix("Book/Name/").strip()] = name.strip()
    return ids, tables


def refresh(game, root=ROOT):
    ids, tables = registered_books(game)
    editor = root / "data/editor_data.json"
    doc = json.loads(editor.read_text(encoding="utf-8"))
    old = {row["id"]: row for row in doc["items_book"]}
    if missing := old.keys() - ids:
        raise ValueError(f"当前游戏缺少已收录的秘籍，取消覆盖：{sorted(missing)}")
    # Validate all locales before writing. Preserve manually curated translations.
    outputs = {}
    for locale, lang in LANGUAGES.items():
        names = tables.get(lang, {})
        if missing := ids - names.keys():
            raise ValueError(f"ItemBook_{lang} 缺少秘籍名称：{sorted(missing)}")
        path = root / f"editor/i18n/terms/{locale}.json"
        terms = json.loads(path.read_text(encoding="utf-8"))
        for key in ids:
            terms["items_book"].setdefault(key, names[key])
        terms["items_book"] = dict(sorted(terms["items_book"].items()))
        outputs[path] = terms
    doc["items_book"] = [
        old.get(key, {"id": key, "name": tables["zh-cn"][key]}) for key in sorted(ids)
    ]
    outputs[editor] = doc
    for path, payload in outputs.items():
        path.write_text(json.dumps(payload, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    return {"books": len(ids), "added": sorted(ids - old.keys())}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--game-dir", required=True, type=Path)
    print(json.dumps(refresh(parser.parse_args().game_dir.resolve())))
