import runpy
import unittest
from pathlib import Path


ROOT = Path(__file__).resolve().parents[2]
TEMPLATE = (ROOT / ".github/pull_request_template.md").read_text(encoding="utf-8")
valid_declaration = runpy.run_path(str(ROOT / "scripts/check_pr_model.py"))["valid_declaration"]


class PullRequestModelTests(unittest.TestCase):
    def test_template_requires_contributor_input(self):
        self.assertFalse(valid_declaration(TEMPLATE))
        for value in ["Qwen3-Coder-30B-A3B", "GPT-5.2、Claude Opus 4.5", "未使用 AI"]:
            with self.subTest(value=value):
                body = TEMPLATE.replace("使用模型：", f"使用模型：{value}")
                self.assertTrue(valid_declaration(body.replace("\n", "\r\n")))

    def test_ignores_examples_and_hidden_fields(self):
        for example in ["<!--\n使用模型：GPT-5\n-->", "> 使用模型：GPT-5",
                        "```text\n使用模型：GPT-5\n```", "~~~\n模型: GPT-5\n~~~",
                        "    使用模型：GPT-5"]:
            with self.subTest(example=example):
                self.assertFalse(valid_declaration(example))
                self.assertTrue(valid_declaration(example + "\n模型: Qwen3-Coder"))

    def test_rejects_empty_placeholder_and_conflicting_fields(self):
        for value in [
            "", "<!-- GPT-5 -->", "\u200b", " **...** ", "请填写模型全名和版本", "TBD", "N/A",
            "模型全名及版本", "模型全名和版本", "无", "GPT-5\n使用模型：未使用 AI",
            "<br/>", "&nbsp;", "<b> </b>", "请输入你的模型", "Model name",
        ]:
            with self.subTest(value=value):
                self.assertFalse(valid_declaration("使用模型：" + value + "\n## 改动说明\n修复问题"))
