"""Exercise xAccessable.dll through ctypes.

Run from any directory:
    python test_dll.py
    python test_dll.py --tree
    python test_dll.py --index 2
"""
from __future__ import annotations

import argparse
import ctypes
import sys
from pathlib import Path


NAME_MAX = 512


class ChatItem(ctypes.Structure):
    _fields_ = [
        ("name", ctypes.c_wchar * NAME_MAX),
        ("x", ctypes.c_int),
        ("y", ctypes.c_int),
        ("width", ctypes.c_int),
        ("height", ctypes.c_int),
        ("offscreen", ctypes.c_int),
        ("unread_count", ctypes.c_int),
    ]


ERRORS = {
    0: "OK",
    1: "found",
    -1: "QQ window not found",
    -2: "process is Low integrity",
    -3: "QQ window is not ready (hidden, minimized, or too small)",
    -4: "UI Automation failed",
    -5: "UI Automation traversal was incomplete",
    -6: "invalid argument",
    -7: "self nickname not found",
}


def locate_dll(explicit: str | None) -> Path:
    if explicit:
        return Path(explicit).resolve()
    here = Path(__file__).resolve().parent
    candidates = [
        here.parent / "x64" / "Debug" / "xAccessable.dll",
        here / "x64" / "Debug" / "xAccessable.dll",
    ]
    existing = [path for path in candidates if path.is_file()]
    if not existing:
        raise FileNotFoundError("xAccessable.dll not found; build the x64 Debug DLL first")
    # Prefer the deployment output, where InputEvent.dll sits beside the DLL.
    return existing[0]


def describe(value: int) -> str:
    return ERRORS.get(value, f"error {value}")


def load(dll_path: Path) -> ctypes.WinDLL:
    dll = ctypes.WinDLL(str(dll_path))
    dll.ShowAccessibilityTree.argtypes = []
    dll.ShowAccessibilityTree.restype = ctypes.c_int
    dll.GetQQChatCount.argtypes = []
    dll.GetQQChatCount.restype = ctypes.c_int
    dll.GetQQChats.argtypes = [ctypes.POINTER(ChatItem), ctypes.c_int]
    dll.GetQQChats.restype = ctypes.c_int
    dll.GetQQChatByIndex.argtypes = [ctypes.c_int, ctypes.POINTER(ChatItem)]
    dll.GetQQChatByIndex.restype = ctypes.c_int
    dll.GetQQSelfName.argtypes = [ctypes.c_wchar_p, ctypes.c_int]
    dll.GetQQSelfName.restype = ctypes.c_int
    return dll


def format_item(index: int, item: ChatItem) -> str:
    return (
        f"[{index:02d}] {item.name!r} "
        f"rect=({item.x},{item.y},{item.width},{item.height}) "
        f"offscreen={item.offscreen} unread={item.unread_count}"
    )


def main() -> int:
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8", errors="replace")

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dll", help="path to xAccessable.dll")
    parser.add_argument("--tree", action="store_true", help="also call ShowAccessibilityTree")
    parser.add_argument("--index", type=int, default=0, help="item to test with GetQQChatByIndex")
    args = parser.parse_args()

    dll_path = locate_dll(args.dll)
    print(f"DLL: {dll_path}")
    print(f"XA_CHAT_ITEM size: {ctypes.sizeof(ChatItem)} bytes")
    dll = load(dll_path)

    if args.tree:
        sys.stdout.flush()
        status = dll.ShowAccessibilityTree()
        print(f"\nShowAccessibilityTree returned {status} ({describe(status)})")

    self_length = dll.GetQQSelfName(None, 0)
    if self_length < 0:
        print(f"GetQQSelfName returned {self_length} ({describe(self_length)})")
    else:
        self_buffer = ctypes.create_unicode_buffer(self_length + 1)
        self_length = dll.GetQQSelfName(self_buffer, len(self_buffer))
        print(f"\nGetQQSelfName: {self_buffer.value!r} (length={self_length})")

    count = dll.GetQQChatCount()
    if count < 0:
        print(f"GetQQChatCount returned {count} ({describe(count)})")
        return 1

    capacity = count
    while True:
        items = (ChatItem * capacity)()
        total = dll.GetQQChats(items, capacity)
        if total < 0:
            print(f"GetQQChats returned {total} ({describe(total)})")
            return 1
        if total <= capacity:
            break
        capacity = total

    print(f"\nGetQQChatCount: {count}; GetQQChats: {total}")
    for index, item in enumerate(items[:total]):
        print(format_item(index, item))

    by_index = ChatItem()
    status = dll.GetQQChatByIndex(args.index, ctypes.byref(by_index))
    if status == 1:
        print(f"\nGetQQChatByIndex({args.index}): {format_item(args.index, by_index)}")
    else:
        print(f"\nGetQQChatByIndex({args.index}) returned {status} ({describe(status)})")

    print(f"\nGetQQChats(NULL, 0) size query: {dll.GetQQChats(None, 0)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
