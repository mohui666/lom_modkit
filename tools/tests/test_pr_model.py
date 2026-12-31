import runpy
import unittest
from pathlib import Path


ROOT = Path(__file__).resolve().parents[2]
TEMPLATE = (ROOT / ".github/pull_request_template.md").read_text(encoding="utf-8")
valid_declaration = runpy.run_path(str(ROOT / "scripts/check_pr_model.py"))["valid_declaration"]


class PullRequestModelTests(unittest.TestCase):
    def test_template_requires_contributor_input(self):
        self.assertFalse(valid_declaration(TEMPLATE))
        for value in ["gpt-6.3-astra", "qwen3-coder-30b-a3b", "deepseek-v3.2", "未使用 AI"]:
            with self.subTest(value=value):
                body = TEMPLATE.replace("使用模型：", f"使用模型：{value}")
                self.assertTrue(valid_declaration(body.replace("\n", "\r\n")))

    def test_checks_every_id_in_a_list(self):
        for separator in ["、", "，", ", "]:
            with self.subTest(separator=separator):
                prefix = "使用模型：gpt-6.3-astra" + separator
                self.assertTrue(valid_declaration(prefix + "claude-opus-4-6"))
                for invalid in ["", "Codex", "未使用 AI", "gpt-6", "请填写"]:
                    self.assertFalse(valid_declaration(prefix + invalid))

    def test_rejects_product_names_and_malformed_ids(self):
        for value in [
            "Codex", "ChatGPT", "claude", "gpt-6", "gpt-latest", "GPT-6（Codex）",
            "GPT-6.3 Astra（gpt-6.3-astra）", "GPT-6.3-ASTRA", "gpt 6.3 astra",
            "gpt--6.3-astra", "gpt-6..3-astra", "gpt-6.3-astra-", "6.3", "v1.0",
            "gpt-6.3-astra / qwen3-coder", "gpt-6.3-astra（主力）",
        ]:
            with self.subTest(value=value):
                self.assertFalse(valid_declaration("使用模型：" + value))

    def test_ignores_examples_and_hidden_fields(self):
        field = "使用模型：gpt-6.3-astra"
        for example in [f"<!--\n{field}\n-->", f"> {field}",
                        f"```text\n{field}\n```", f"~~~\n{field}\n~~~", f"    {field}"]:
            with self.subTest(example=example):
                self.assertFalse(valid_declaration(example))
                self.assertTrue(valid_declaration(example + "\n模型: qwen3-coder"))

    def test_rejects_empty_placeholder_and_conflicting_fields(self):
        for value in [
            "", "<!-- gpt-6.3-astra -->", "\u200b", " **...** ", "请填写模型 ID", "TBD", "N/A",
            "模型 ID", "无", "gpt-6.3-astra\n使用模型：未使用 AI",
            "<br/>", "&nbsp;", "<b> </b>", "请输入你的模型", "Model name",
        ]:
            with self.subTest(value=value):
                self.assertFalse(valid_declaration("使用模型：" + value + "\n## 改动说明\n修复问题"))
