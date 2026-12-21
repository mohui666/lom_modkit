"""The book picker follows ItemDatabase.Books, including non-story grants."""
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import extract_editor_data
import extract_i18n_terms
import refresh_book_catalog as catalog


class BookCatalogTests(unittest.TestCase):
    def test_editor_and_all_locales_cover_registered_books(self):
        editor = json.loads((catalog.ROOT / "data/editor_data.json").read_text(encoding="utf-8"))
        books = extract_editor_data.book_catalog(editor)
        self.assertEqual(len(books), len(editor["items_book"]))
        self.assertEqual(books["8002"], "破金策")
        added = {"2010", "2200", "2402", "4000", "4007", "6014", "6015", "7019", "8002", "9001", "9002"}
        self.assertTrue(added <= books.keys())
        self.assertEqual(extract_editor_data.book_catalog({}).keys(), books.keys())
        with tempfile.TemporaryDirectory() as empty, patch.object(extract_i18n_terms, "RAW", Path(empty)):
            for locale, lang in catalog.LANGUAGES.items():
                terms = extract_i18n_terms.build_lang(lang, locale)["items_book"]
                self.assertEqual(terms.keys(), books.keys(), locale)
                self.assertTrue(all(terms.values()))

    def test_refresh_keeps_curated_names_and_refuses_incomplete_updates(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            editor = root / "data/editor_data.json"
            editor.parent.mkdir()
            editor.write_text('{"items_book":[{"id":"0000","name":"Diary"}]}', encoding="utf-8")
            terms = root / "editor/i18n/terms"
            terms.mkdir(parents=True)
            for locale in catalog.LANGUAGES:
                (terms / f"{locale}.json").write_text(
                    '{"items_book":{"0000":"Diary"}}', encoding="utf-8"
                )
            names = {"0000": "old", "8002": "破金策", "9999": "text only"}
            tables = {lang: dict(names) for lang in catalog.LANGUAGES.values()}
            ids = {"0000", "8002"}
            with patch.object(catalog, "registered_books", return_value=(ids, tables)):
                self.assertEqual(catalog.refresh(None, root)["added"], ["8002"])
                self.assertEqual(catalog.refresh(None, root)["added"], [])
                self.assertEqual(extract_editor_data.book_catalog(json.loads(editor.read_text(encoding="utf-8"))),
                                 {"0000": "Diary", "8002": "破金策"})
                before = {p: p.read_bytes() for p in root.rglob("*.json")}
                del tables["kr"]["8002"]
                with self.assertRaisesRegex(ValueError, "ItemBook_kr"):
                    catalog.refresh(None, root)
                ids.remove("8002")
                with self.assertRaisesRegex(ValueError, "8002"):
                    catalog.refresh(None, root)
                self.assertEqual(before, {p: p.read_bytes() for p in before})
