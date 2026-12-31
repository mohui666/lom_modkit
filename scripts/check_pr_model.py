"""Check the model declaration in a pull request body supplied on stdin."""

import re
import sys


def valid_model_id(value: str) -> bool:
    # Check the shape of an ID without maintaining a list of provider models.
    return (
        re.fullmatch(r"[a-z][a-z0-9]*(?:-[a-z0-9]+|\.[0-9]+)+", value) is not None
        and "-" in value
        and any(c.isdigit() for c in value)
        and not re.fullmatch(r"[a-z]+-[0-9]+", value)
    )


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
    value = declarations[0].strip()
    if re.fullmatch(r"未使用\s*AI", value, re.IGNORECASE):
        return True
    return all(valid_model_id(item.strip()) for item in re.split(r"[、，,]", value))


if __name__ == "__main__":
    if not valid_declaration(sys.stdin.buffer.read().decode("utf-8")):
        print("::error::请在 PR 正文单独一行填写具体模型 ID，格式如“使用模型：gpt-6.3-astra”。"
              "多个 ID 用顿号分隔。全程手动完成请写“使用模型：未使用 AI”。")
        sys.exit(1)
