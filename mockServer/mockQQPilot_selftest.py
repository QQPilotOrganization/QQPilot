#!/usr/bin/env python3
"""mockQQPilot 的自检。

在本地随机端口启动 mockQQPilot，用 ``websockets`` 客户端模拟插件，验证：
鉴权、GetChatNames、GetMessages、SendMessage、主动推送和聊天历史。

    python mockQQPilot_selftest.py
"""

from __future__ import annotations

import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
if str(HERE) not in sys.path:
    sys.path.insert(0, str(HERE))

for _stream in (sys.stdout, sys.stderr):
    if hasattr(_stream, "reconfigure"):
        _stream.reconfigure(encoding="utf-8", errors="replace")

from websockets.sync.client import connect

import ws_check
from mockQQPilot import MockQQPilot

checks = 0
failures = 0


def check(ok: bool, name: str, detail: str = "") -> None:
    global checks, failures
    checks += 1
    if ok:
        print(f"  [ok] {name}")
        return
    failures += 1
    print(f"  [失败] {name}" + (f"：{detail}" if detail else ""))


def run_tests() -> None:
    server = MockQQPilot(
        port=0,
        api_key="secret",
        chats=["测试群", "文件传输助手"],
        verbose=False,
    ).start()
    try:
        with ws_check.Client(server.url, timeout=3) as client:
            reply = client.request({"operation": "GetChatNames"})
        check(
            reply == {"ok": False, "why": "未验证"},
            "缺少 api_key 时返回未验证",
            repr(reply),
        )

        with ws_check.Client(server.url, timeout=3, api_key="wrong") as client:
            reply = client.request({"operation": "GetChatNames"})
        check(
            reply == {"ok": False, "why": "未验证"},
            "错误的 api_key 返回未验证",
            repr(reply),
        )

        pushes: list[dict] = []
        with ws_check.Client(
            server.url, timeout=3, api_key="secret", on_push=pushes.append
        ) as client:
            reply = client.request({"operation": "GetChatNames"})
            check(
                reply == {"chatNames": ["测试群", "文件传输助手"]},
                "鉴权后 GetChatNames 返回预置聊天",
                repr(reply),
            )

            reply = client.request({"operation": "GetMessages", "identifier": "测试群"})
            check(
                reply == {"ok": True, "messages": []},
                "空聊天的 GetMessages 返回空列表",
                repr(reply),
            )

            reply = client.request(
                {"operation": "GetMessages", "identifier": "不存在的群聊"}
            )
            check(
                reply == {"ok": False, "why": "不存在的群聊"},
                "不存在的聊天返回错误",
                repr(reply),
            )

            reply = client.request(
                ws_check.build_send_payload("测试群", "插件发的消息")
            )
            check(reply == {"ok": True}, "SendMessage 返回 ok", repr(reply))
            sent = server.sent_messages[-1]
            check(
                sent["chatName"] == "测试群"
                and sent["content"] == "插件发的消息"
                and sent["ownByMySelf"] is True,
                "SendMessage 被记录到 sent_messages",
                repr(sent),
            )

            reply = client.request({"operation": "GetMessages", "identifier": "测试群"})
            last = reply["messages"][-1]
            check(
                last["content"] == "插件发的消息" and last["ownByMySelf"] is True,
                "SendMessage 追加到聊天历史",
                repr(last),
            )

            server.push_incoming("测试群", "来自 QQ 的新消息", sender="Bob")
            reply = client.request({"operation": "GetMessages", "identifier": "测试群"})
            push = pushes[0] if pushes else {}
            check(
                len(pushes) == 1
                and push.get("operation") == "NewMessage"
                and push.get("chatName") == "测试群"
                and push.get("authorization") == "secret"
                and push["messages"][0]["name"] == "Bob"
                and push["messages"][0]["content"] == "来自 QQ 的新消息",
                "已鉴权客户端收到带 authorization 的 NewMessage",
                repr(pushes),
            )
            pushed = reply["messages"][-1]
            check(
                pushed["name"] == "Bob"
                and pushed["content"] == "来自 QQ 的新消息"
                and pushed["ownByMySelf"] is False,
                "主动推送的新消息也写入聊天历史",
                repr(pushed),
            )

        with connect(server.url) as raw:
            time.sleep(0.1)
            server.push_incoming("测试群", "不应推送给未鉴权连接")
            leaked = None
            try:
                leaked = raw.recv(timeout=0.3)
            except TimeoutError:
                pass
            check(
                leaked is None,
                "未鉴权连接收不到 NewMessage 推送",
                repr(leaked),
            )
    finally:
        server.stop()

    # 不设 api_key 时所有连接都能直接使用并收到推送。
    server = MockQQPilot(port=0, chats=["测试群"], verbose=False).start()
    try:
        pushes = []
        with ws_check.Client(server.url, timeout=3, on_push=pushes.append) as client:
            server.push_incoming("测试群", "无需鉴权的推送")
            reply = client.request({"operation": "GetChatNames"})
            check(
                reply == {"chatNames": ["测试群"]},
                "未设置 api_key 时 GetChatNames 正常返回",
                repr(reply),
            )
            check(
                len(pushes) == 1
                and pushes[0].get("authorization") == ""
                and pushes[0]["messages"][0]["content"] == "无需鉴权的推送",
                "未设置 api_key 时所有连接都能收到 NewMessage",
                repr(pushes),
            )
    finally:
        server.stop()


def main(argv: list[str]) -> int:
    run_tests()
    print()
    if failures:
        print(f"失败 {failures} / {checks}")
        return 1
    print(f"Pass.（{checks} 项检查）")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
