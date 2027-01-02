#!/usr/bin/env python3
"""mockQQPilot：不依赖 QQ 和 QQPilot 本体的 WebSocket 模拟服务端。

用来测试各种连接 QQPilot WebSocket API 的插件/桥接框架：插件把地址指向本服务，
控制台可以注入“收到新消息”，插件发来的 SendMessage 会被记录并追加到聊天历史。

启动：
    python mockQQPilot.py
    python mockQQPilot.py --port 8765 --api-key secret
    python mockQQPilot.py --chats 测试群 工作群 --self-name neko

接口与 ``documentation/websocketAPI.md`` 一致：
    GetChatNames / GetMessages / SendMessage / NewMessage
"""

from __future__ import annotations

import argparse
import itertools
import json
import os
import shlex
import sys
import threading
import time
from datetime import datetime
from pathlib import Path
from typing import Any

try:
    from websockets.sync.server import serve
except ImportError:  # pragma: no cover - 只在没装 websockets 的环境里出现
    print(
        "缺少 websockets。请在 mockServer 的虚拟环境里运行，"
        "或执行: python -m pip install websockets",
        file=sys.stderr,
    )
    raise SystemExit(2)

for _stream in (sys.stdout, sys.stderr):
    if hasattr(_stream, "reconfigure"):
        _stream.reconfigure(encoding="utf-8", errors="replace", line_buffering=True)

DEFAULT_CHATS = ["测试群", "文件传输助手"]
DEFAULT_SENDER = "Alice"


def now_iso() -> str:
    return datetime.now().astimezone().isoformat(timespec="milliseconds")


def string_list(value: Any) -> list[str]:
    if not isinstance(value, list):
        return []
    return [item for item in value if isinstance(item, str)]


class _Client:
    def __init__(self, client_id: int, websocket: Any) -> None:
        self.client_id = client_id
        self.websocket = websocket
        self.authorized = False
        self._send_lock = threading.Lock()

    def send_json(self, payload: dict[str, Any]) -> bool:
        text = json.dumps(payload, ensure_ascii=False)
        # websockets 的同步连接不允许并发 send，回复和主动推送共用一把锁。
        with self._send_lock:
            try:
                self.websocket.send(text)
                return True
            except Exception:  # noqa: BLE001 - 客户端断开时忽略
                return False


class MockQQPilot:
    """可导入使用的 mock QQPilot WebSocket 服务端。

    典型用法：
        server = MockQQPilot(port=0, api_key="secret").start()
        try:
            ... # 让插件连接 server.url
            server.push_incoming("测试群", "你好", sender="Alice")
        finally:
            server.stop()
    """

    def __init__(
        self,
        host: str = "127.0.0.1",
        port: int = 8765,
        *,
        api_key: str = "",
        chats: list[str] | None = None,
        self_name: str = "neko",
        sender: str = DEFAULT_SENDER,
        verbose: bool = True,
    ) -> None:
        self.host = host
        self.port = port
        self.api_key = api_key or ""
        self.self_name = self_name
        self.sender = sender
        self.verbose = verbose
        # 普通 dict 保持插入顺序，GetChatNames 的顺序与创建顺序一致。
        self.chats: dict[str, list[dict[str, Any]]] = {
            name: [] for name in (DEFAULT_CHATS if chats is None else chats)
        }
        self.sent_messages: list[dict[str, Any]] = []
        self._clients: dict[int, _Client] = {}
        self._next_id = itertools.count(1)
        self._lock = threading.Lock()
        self._server = None
        self._thread: threading.Thread | None = None

    @property
    def url(self) -> str:
        return f"ws://{self.host}:{self.port}"

    def _log(self, text: str) -> None:
        if self.verbose:
            print(f"[{time.strftime('%H:%M:%S')}] {text}", flush=True)

    def _message(
        self,
        content: str,
        name: str,
        own: bool,
        *,
        images: list[str] | None = None,
        audios: list[str] | None = None,
        files: list[str] | None = None,
        time_text: str | None = None,
    ) -> dict[str, Any]:
        return {
            "time": time_text or now_iso(),
            "name": name,
            "realName": name,
            "content": content,
            "ownByMySelf": own,
            "image": list(images or []),
            "audios": list(audios or []),
            "files": list(files or []),
        }

    @staticmethod
    def _message_view(message: dict[str, Any], *, push: bool) -> dict[str, Any]:
        view = {
            "time": message["time"],
            "name": message["name"],
            "realName": message["realName"],
            "content": message["content"],
            "ownByMySelf": message["ownByMySelf"],
            "image": list(message["image"]),
        }
        if not push:
            view["audios"] = list(message["audios"])
            view["files"] = list(message["files"])
        return view

    def push_incoming(
        self,
        chat_name: str,
        content: str,
        *,
        sender: str | None = None,
        images: list[str] | None = None,
        audios: list[str] | None = None,
        files: list[str] | None = None,
        time_text: str | None = None,
    ) -> dict[str, Any]:
        """模拟 QQ 收到一条新消息：追加到历史并推送给已鉴权客户端。"""
        sender = sender or self.sender
        message = self._message(
            content,
            sender,
            False,
            images=images,
            audios=audios,
            files=files,
            time_text=time_text,
        )
        payload = {
            "operation": "NewMessage",
            "authorization": self.api_key,
            "chatName": chat_name,
            "messages": [self._message_view(message, push=True)],
        }
        with self._lock:
            self.chats.setdefault(chat_name, []).append(message)
            clients = [
                client for client in self._clients.values() if client.authorized
            ]
        for client in clients:
            client.send_json(payload)
        self._log(f"推送 NewMessage {chat_name} / {sender}: {content}（{len(clients)} 个客户端）")
        return payload

    def reset(self) -> None:
        with self._lock:
            for messages in self.chats.values():
                messages.clear()
            self.sent_messages.clear()

    def _record_sent(
        self, chat_name: str, items: list[dict[str, Any]]
    ) -> list[dict[str, Any]]:
        recorded: list[dict[str, Any]] = []
        with self._lock:
            history = self.chats.setdefault(chat_name, [])
            for item in items:
                images = string_list(item.get("image"))
                if not images:
                    images = string_list(item.get("images"))
                message = self._message(
                    item.get("content") if isinstance(item.get("content"), str) else "",
                    self.self_name,
                    True,
                    images=images,
                    audios=string_list(item.get("audios")),
                    files=string_list(item.get("files")),
                )
                history.append(message)
                view = self._message_view(message, push=False)
                record = {"chatName": chat_name, **view}
                self.sent_messages.append(record)
                recorded.append(record)
        return recorded

    def _handle_text(self, client: _Client, raw: str) -> None:
        try:
            payload = json.loads(raw)
        except json.JSONDecodeError as error:
            with self._lock:
                authorized = client.authorized
            why = "未验证" if self.api_key and not authorized else f"无效的 JSON: {error}"
            client.send_json({"ok": False, "why": why})
            return

        if not isinstance(payload, dict):
            with self._lock:
                authorized = client.authorized
            why = (
                "未验证"
                if self.api_key and not authorized
                else "无效的 JSON: 顶层不是对象"
            )
            client.send_json({"ok": False, "why": why})
            return

        if self.api_key and payload.get("authorization") != self.api_key:
            client.send_json({"ok": False, "why": "未验证"})
            return
        with self._lock:
            client.authorized = True

        operation = payload.get("operation")
        if operation == "GetChatNames":
            with self._lock:
                names = list(self.chats)
            client.send_json({"chatNames": names})
            self._log(f"GetChatNames -> {names}")
            return

        if operation == "GetMessages":
            identifier = payload.get("identifier")
            if not isinstance(identifier, str):
                client.send_json({"ok": False, "why": "缺少 identifier"})
                return
            with self._lock:
                history = self.chats.get(identifier)
                if history is None:
                    client.send_json({"ok": False, "why": "不存在的群聊"})
                    return
                messages = [
                    self._message_view(message, push=False) for message in history
                ]
            client.send_json({"ok": True, "messages": messages})
            self._log(f"GetMessages {identifier} -> {len(messages)} 条")
            return

        if operation == "SendMessage":
            identifier = payload.get("identifier")
            if not isinstance(identifier, str):
                client.send_json({"ok": False, "why": "缺少 identifier"})
                return
            items = payload.get("messages")
            if not isinstance(items, list):
                client.send_json({"ok": False, "why": "缺少 messages"})
                return
            if not items:
                client.send_json({"ok": False, "why": "messages 为空"})
                return
            if not all(isinstance(item, dict) for item in items):
                client.send_json({"ok": False, "why": "消息格式无效"})
                return
            with self._lock:
                exists = identifier in self.chats
            if not exists:
                client.send_json({"ok": False, "why": "不存在的群聊"})
                return
            recorded = self._record_sent(identifier, items)
            for record in recorded:
                self._log(
                    f"收到插件发送 SendMessage {identifier} / {record['name']}: "
                    f"{record['content']}"
                )
            client.send_json({"ok": True})
            return

        client.send_json({"ok": False, "why": f"未知操作: {operation}"})

    def _handle(self, websocket: Any) -> None:
        with self._lock:
            client = _Client(next(self._next_id), websocket)
            client.authorized = not bool(self.api_key)
            self._clients[client.client_id] = client
        self._log(f"客户端 #{client.client_id} 已连接")
        try:
            for raw in websocket:
                if isinstance(raw, bytes):
                    try:
                        raw = raw.decode("utf-8")
                    except UnicodeDecodeError:
                        client.send_json({"ok": False, "why": "无效的 JSON: 不是 UTF-8"})
                        continue
                self._handle_text(client, raw)
        except Exception:  # noqa: BLE001 - 客户端断开
            pass
        finally:
            with self._lock:
                self._clients.pop(client.client_id, None)
            self._log(f"客户端 #{client.client_id} 已断开")

    def start(self) -> "MockQQPilot":
        self._server = serve(self._handle, self.host, self.port, max_size=None)
        self.port = self._server.socket.getsockname()[1]
        self._thread = threading.Thread(
            target=self._server.serve_forever, daemon=True
        )
        self._thread.start()
        return self

    def stop(self) -> None:
        if self._server is not None:
            self._server.shutdown()
            if self._thread is not None:
                self._thread.join(timeout=3)
            self._server = None
            self._thread = None

    def __enter__(self) -> "MockQQPilot":
        return self.start()

    def __exit__(self, exc_type: Any, exc: Any, traceback: Any) -> None:
        self.stop()

    def print_status(self) -> None:
        auth = "已启用（--api-key）" if self.api_key else "未设置（不验证）"
        print("=" * 68)
        print("mockQQPilot 已启动")
        print(f"  地址      : {self.url}")
        print(f"  鉴权      : {auth}")
        print(f"  聊天      : {', '.join(self.chats)}")
        print(f"  自身昵称  : {self.self_name}")
        print("-" * 68)
        print("命令:")
        print("  push <聊天名> <内容>           模拟收到一条新消息并推送")
        print("  pushfrom <聊天名> <发送者> <内容>")
        print("  chats / history [聊天名] / sent")
        print("  reset / help / quit")
        print("=" * 68)

    def _command(self, line: str) -> bool:
        """处理一条控制台命令；返回 False 表示退出。"""
        try:
            tokens = shlex.split(line, posix=False)
        except ValueError as error:
            print(f"命令解析失败: {error}", file=sys.stderr)
            return True
        tokens = [_strip_quotes(token) for token in tokens]
        if not tokens:
            return True
        command = tokens[0].lower()
        if command in ("quit", "exit"):
            return False
        if command in ("help", "?"):
            self.print_status()
            return True
        if command == "chats":
            with self._lock:
                names = [f"{name}（{len(messages)} 条）" for name, messages in self.chats.items()]
            print("\n".join(names) if names else "（没有聊天）")
            return True
        if command == "history":
            with self._lock:
                if len(tokens) > 1:
                    name = tokens[1]
                    if name not in self.chats:
                        print(f"不存在的群聊: {name}")
                        return True
                    snapshot = self.chats[name]
                else:
                    snapshot = self.chats
                text = json.dumps(snapshot, ensure_ascii=False, indent=2)
            print(text)
            return True
        if command == "sent":
            with self._lock:
                text = json.dumps(self.sent_messages, ensure_ascii=False, indent=2)
            print(text)
            return True
        if command == "reset":
            self.reset()
            print("已清空聊天历史和发送记录")
            return True
        if command in ("push", "pushfrom"):
            if command == "push" and len(tokens) < 3:
                print("用法: push <聊天名> <内容>", file=sys.stderr)
                return True
            if command == "pushfrom" and len(tokens) < 4:
                print("用法: pushfrom <聊天名> <发送者> <内容>", file=sys.stderr)
                return True
            chat_name = tokens[1]
            sender = self.sender if command == "push" else tokens[2]
            content = " ".join(tokens[2:] if command == "push" else tokens[3:])
            self.push_incoming(chat_name, content, sender=sender)
            return True
        print(f"未知命令: {command}（输入 help 查看命令）", file=sys.stderr)
        return True

    def run_console(self) -> None:
        self.print_status()
        while True:
            try:
                line = input("mock> ").strip()
            except KeyboardInterrupt:
                print()
                break
            except EOFError:
                # 标准输入被关闭（例如后台启动）时继续提供服务，直到 Ctrl+C。
                print("标准输入已关闭，服务器继续运行；按 Ctrl+C 结束。", flush=True)
                try:
                    while True:
                        time.sleep(0.5)
                except KeyboardInterrupt:
                    pass
                break
            if not self._command(line):
                break


def _strip_quotes(token: str) -> str:
    if len(token) >= 2 and token[0] == token[-1] and token[0] in "\"'":
        return token[1:-1]
    return token


def parse_args(argv: list[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="mockQQPilot：用于测试 QQPilot WebSocket 插件的假 QQPilot 服务端",
        formatter_class=argparse.RawDescriptionHelpFormatter,
        epilog=(
            "控制台命令:\n"
            "  push <聊天名> <内容>             模拟收到来自默认发送者的一条新消息\n"
            "  pushfrom <聊天名> <发送者> <内容> 模拟来自指定发送者的新消息\n"
            "  chats / history [聊天名] / sent / reset / help / quit\n"
        ),
    )
    parser.add_argument("--host", default="127.0.0.1", help="监听地址（默认 127.0.0.1）")
    parser.add_argument("--port", type=int, default=8765, help="监听端口（默认 8765）")
    parser.add_argument(
        "--api-key",
        default=os.environ.get("QQPILOT_LLM_API_KEY", ""),
        help="要求客户端带着这个 api_key 鉴权（默认读取 QQPILOT_LLM_API_KEY；为空则不验证）",
    )
    parser.add_argument(
        "--chats",
        nargs="+",
        default=list(DEFAULT_CHATS),
        help="预置的聊天名称（默认：测试群 文件传输助手）",
    )
    parser.add_argument("--sender", default=DEFAULT_SENDER, help="push 命令默认的发送者")
    parser.add_argument("--self-name", default="neko", help="客户端发消息时使用的自身昵称")
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(sys.argv[1:] if argv is None else argv)
    server = MockQQPilot(
        args.host,
        args.port,
        api_key=args.api_key,
        chats=args.chats,
        self_name=args.self_name,
        sender=args.sender,
    )
    try:
        server.start()
    except OSError as error:
        print(f"启动失败: {error}", file=sys.stderr)
        return 1
    try:
        server.run_console()
    finally:
        server.stop()
    return 0


if __name__ == "__main__":
    sys.exit(main())
