"""Check the model declaration in a pull request body supplied on stdin."""

import html
import re
import sys
import unicodedata


def valid_declaration(body: str) -> bool:
    body = re.sub(r"<!--.*?(?:-->|\Z)", "", body, flags=re.DOTALL)
    fence = ""
    declarations = []
    for line in body.splitlines():
        if fence:
            if line.strip().startswith(fence) and not line.strip().strip(fence[0]):
                fence = ""
            continue
        start = re.match(r" {0,3}(`{3,}|~{3,})", line)
        if start:
            fence = start[1]
            continue
        field = re.fullmatch(r" {0,3}(?:使用)?模型\s*[:：](.*)", line)
        if field:
            declarations.append(field[1])

    if len(declarations) != 1:
        return False
    visible = html.unescape(re.sub(r"</?[a-zA-Z][^>]*>", "", declarations[0]))
    value = unicodedata.normalize("NFKC", visible).casefold()
    key = "".join(c for c in value if c.isalnum())
    if key == "未使用ai":
        return True
    if key in {
        "", "na", "none", "null", "unknown", "tbd", "todo", "ai", "无", "未知",
        "未使用", "默认", "模型", "模型名称", "模型全名", "模型全名及版本", "模型全名和版本",
        "未填写", "待定", "model", "modelname", "模型名称及版本", "模型名称和版本",
    }:
        return False
    return not key.startswith(("请填", "请在", "请输入", "请提供", "待填", "待补充"))


if __name__ == "__main__":
    if not valid_declaration(sys.stdin.buffer.read().decode("utf-8")):
        print("::error::请在 PR 正文单独一行填写“使用模型：模型全名及版本”。"
              "使用多个模型请一起列出。全程手动完成请写“使用模型：未使用 AI”。")
        sys.exit(1)
