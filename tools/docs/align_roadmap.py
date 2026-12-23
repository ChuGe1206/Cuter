"""已废弃的路线图对齐脚本：只读提示，绝不修改文档。

2026-10-04 的旧版本会在一份很长的 `- [ ]` / `- [x]` 清单里逐条替换；那份路线图
后来改成了现在这种短的“状态摘要 + 未做项”格式，旧 `EDITS` 一条也匹配不上。
继续保留替换逻辑会误导维护者以为这里能自动更新进度，因此 2026-12-19 起只读检查：

* 不写任何文件，即使调用者传了 `--write` 也只提示该参数已失效；
* 不修改 docs/roadmap.md，不返回失败退出码（恒为 0）；
* 当前进度以 docs/roadmap.md、CHANGELOG.md 与 docs/BUG-AUDIT.md 为准，由维护者手动更新。

用法（仓库根目录或任意目录均可）：
    python -B tools/docs/align_roadmap.py
"""

from __future__ import annotations

import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TARGET = ROOT / "docs" / "roadmap.md"


def main() -> int:
    if "--write" in sys.argv:
        print("DEPRECATED: --write 已失效；本脚本只读，不会修改 docs/roadmap.md。")
    print("DEPRECATED: align_roadmap.py 的旧 checklist 替换逻辑已移除，本次不写任何文件。")

    if not TARGET.exists():
        print("WARN: 找不到 docs/roadmap.md；没有可检查的路线图。")
        return 0

    lines = TARGET.read_text(encoding="utf-8").splitlines()
    old_checkboxes = [line for line in lines if "- [ ]" in line or "- [x]" in line]
    if old_checkboxes:
        print(
            f"WARN: docs/roadmap.md 仍含 {len(old_checkboxes)} 行旧式勾选框；"
            "本脚本不会改它们，请手动按现行格式整理。"
        )
    else:
        print("OK: docs/roadmap.md 使用现行摘要格式（无旧式 - [ ]/- [x] 清单）。")
    print(
        "当前进度请人工维护；证据口径见 docs/BUG-AUDIT.md、CHANGELOG.md 与 docs/HANDOFF.md。"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
