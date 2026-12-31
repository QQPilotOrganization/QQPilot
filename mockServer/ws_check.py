#!/usr/bin/env python3
"""QQPilot WebSocket API 的测试客户端。

QQPilot 在 ``server_url = websocket`` 时自己是 WebSocket 服务端；这个脚本作为客户端
连接它，用来手动测试 ``documentation/websocketAPI.md`` 里的四个操作。

运行前先让 QQPilot 进入 WebSocket 模式（默认 ``ws://127.0.0.1:8765``），然后：

    python ws_check.py names
    python ws_check.py messages 112341234345345
    python ws_check.py send 112341234345345 "你好" --image x64/test1.png
    python ws_check.py listen
    python ws_check.py --api-key 你的api_key names

``send`` 的图片走协议里的裸 base64（``image``），音频/文件走 data URL
（``audios`` / ``files``），和文档里的形状一致。
"""

from __future__ import annotations

import argparse
import base64
import json
import mimetypes
import os
import sys
import time
from pathlib import Path
from typing import Any, Callable

try:
    from websockets.exceptions import WebSocketException
    from websockets.sync.client import connect
except ImportError:  # pragma: no cover - 只在没装 websockets 的环境里出现
    print(
        "缺少 websockets。请在 mockServer 的虚拟环境里运行，"
        "或执行: python -m pip install websockets",
        file=sys.stderr,
    )
    raise SystemExit(2)

DEFAULT_URL = "ws://127.0.0.1:8765"
DEFAULT_TIMEOUT = 15.0

for _stream in (sys.stdout, sys.stderr):
    if hasattr(_stream, "reconfigure"):
        _stream.reconfigure(encoding="utf-8", errors="replace")


def print_json(message: Any) -> None:
    print(json.dumps(message, ensure_ascii=False, indent=2), flush=True)


def is_push(message: Any) -> bool:
    return isinstance(message, dict) and message.get("operation") == "NewMessage"


def is_error(message: Any) -> bool:
    """QQPilot 的业务错误统一是 ``{"ok": false, "why": ...}``。"""
    return isinstance(message, dict) and message.get("ok") is False


def encode_file(path: str | Path, *, data_url: bool) -> str:
    """读文件并编码；``data_url=False`` 返回裸 base64，否则返回 data URL。"""
    file = Path(path)
    try:
        data = file.read_bytes()
    except OSError as error:
        raise ValueError(f"读取附件失败 {file}: {error}") from error
    encoded = base64.b64encode(data).decode("ascii")
    if not data_url:
        return encoded
    mime = mimetypes.guess_type(file.name)[0] or "application/octet-stream"
    return f"data:{mime};base64,{encoded}"


def build_send_payload(
    identifier: str,
    content: str = "",
    *,
    images: list[str | Path] | None = None,
    audios: list[str | Path] | None = None,
    files: list[str | Path] | None = None,
) -> dict[str, Any]:
    """拼出 SendMessage 请求；没有正文也没有附件时直接报错，避免误发空消息。"""
    message: dict[str, Any] = {"content": content}
    if images:
        message["image"] = [encode_file(path, data_url=False) for path in images]
    if audios:
        message["audios"] = [encode_file(path, data_url=True) for path in audios]
    if files:
        message["files"] = [encode_file(path, data_url=True) for path in files]
    if not content and not (images or audios or files):
        raise ValueError("send 至少需要正文或一个 --image / --audio / --file 附件")
    return {
        "operation": "SendMessage",
        "identifier": identifier,
        "messages": [message],
    }


class Client:
    """一个同步的 QQPilot WebSocket 连接。

    QQPilot 在主动推送 ``NewMessage`` 时可能把请求回复排在推送之后，所以
    ``request()`` 会一边等回复一边把先到的推送交给 ``on_push``。
    """

    def __init__(
        self,
        url: str = DEFAULT_URL,
        timeout: float = DEFAULT_TIMEOUT,
        on_push: Callable[[Any], None] | None = None,
        api_key: str = "",
    ) -> None:
        self.url = url
        self.timeout = timeout
        self.on_push = on_push or print_json
        self.api_key = api_key
        self.websocket = None
        self._connection = None

    def __enter__(self) -> "Client":
        # 不限制单条消息大小：GetMessages 里的图片 base64 可能超过默认的 1 MiB。
        # websockets 17.4 要求 connect() 的返回值必须按上下文管理器使用。
        self._connection = connect(
            self.url,
            open_timeout=self.timeout,
            close_timeout=1,
            max_size=None,
            proxy=None,
        )
        self.websocket = self._connection.__enter__()
        return self

    def __exit__(self, exc_type: Any, exc: Any, traceback: Any) -> None:
        if self._connection is not None:
            try:
                self._connection.__exit__(exc_type, exc, traceback)
            except Exception:  # 关闭失败不影响已拿到的结果
                pass
            self._connection = None
            self.websocket = None

    def _recv(self, deadline: float | None = None) -> Any:
        if self.websocket is None:
            raise RuntimeError("尚未连接")
        if deadline is None:
            raw = self.websocket.recv()
        else:
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                raise TimeoutError
            try:
                raw = self.websocket.recv(timeout=remaining)
            except TimeoutError as error:
                raise TimeoutError("等待 QQPilot 回复超时") from error
        if isinstance(raw, bytes):
            raw = raw.decode("utf-8", errors="replace")
        try:
            return json.loads(raw)
        except json.JSONDecodeError as error:
            raise ValueError(f"QQPilot 返回了非 JSON 文本: {raw[:200]!r}") from error

    def request(self, payload: dict[str, Any], timeout: float | None = None) -> Any:
        """发送一个请求并返回第一条非推送消息，期间收到的推送交给 on_push。"""
        if self.websocket is None:
            raise RuntimeError("尚未连接")
        if self.api_key:
            payload = {**payload, "authorization": self.api_key}
        self.websocket.send(json.dumps(payload, ensure_ascii=False))
        deadline = time.monotonic() + (self.timeout if timeout is None else timeout)
        while True:
            message = self._recv(deadline)
            if is_push(message):
                self.on_push(message)
                continue
            return message

    def listen(self, seconds: float = 0.0) -> int:
        """打印收到的所有消息（主要是 NewMessage 推送）；seconds=0 表示直到 Ctrl+C。"""
        deadline = None if seconds <= 0 else time.monotonic() + seconds
        count = 0
        while True:
            try:
                message = self._recv(deadline)
            except TimeoutError:
                if deadline is None:
                    raise
                break
            self.on_push(message)
            count += 1
        return count


def parse_args(argv: list[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="测试 QQPilot 的 WebSocket API（默认 ws://127.0.0.1:8765）",
        epilog=(
            "例子:\n"
            "  python ws_check.py names\n"
            "  python ws_check.py --api-key 你的api_key names\n"
            "  python ws_check.py messages 112341234345345\n"
            "  python ws_check.py send 112341234345345 你好 --image x64/test1.png\n"
            "  python ws_check.py send 112341234345345 --file README.md\n"
            "  python ws_check.py listen --seconds 30"
        ),
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    parser.add_argument("--url", default=DEFAULT_URL, help=f"QQPilot WebSocket 地址（默认 {DEFAULT_URL}）")
    parser.add_argument(
        "--api-key",
        default=os.environ.get("QQPILOT_LLM_API_KEY", ""),
        help="服务器 api_key（也可以设置环境变量 QQPILOT_LLM_API_KEY）",
    )
    parser.add_argument(
        "--timeout",
        type=float,
        default=DEFAULT_TIMEOUT,
        help=f"连接和等待回复的秒数（默认 {DEFAULT_TIMEOUT:g}）",
    )
    sub = parser.add_subparsers(dest="command", required=True)

    sub.add_parser("names", help="发送 GetChatNames")
    messages = sub.add_parser("messages", help="发送 GetMessages")
    messages.add_argument("identifier", help="聊天名称")
    send = sub.add_parser("send", help="发送 SendMessage")
    send.add_argument("identifier", help="聊天名称")
    send.add_argument("content", nargs="?", default="", help="消息正文（可省略，只发附件）")
    send.add_argument("--image", action="append", default=[], help="图片路径，可重复")
    send.add_argument("--audio", action="append", default=[], help="音频路径，可重复（发 data URL）")
    send.add_argument("--file", action="append", default=[], help="文件路径，可重复（发 data URL）")
    listen = sub.add_parser("listen", help="只接收并打印 NewMessage 推送")
    listen.add_argument("--seconds", type=float, default=0.0, help="监听秒数；0 表示直到 Ctrl+C")
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(sys.argv[1:] if argv is None else argv)
    try:
        if args.command == "listen":
            with Client(args.url, args.timeout, api_key=args.api_key) as client:
                # 设置 api_key 时，连接必须先通过一次带 authorization 的请求才会收到推送。
                auth_reply = client.request({"operation": "GetChatNames"})
                if is_error(auth_reply) and auth_reply.get("why") == "未验证":
                    print_json(auth_reply)
                    return 1
                print(f"已连接 {args.url}，等待消息（Ctrl+C 退出）...", flush=True)
                count = client.listen(args.seconds)
                print(f"共收到 {count} 条消息", flush=True)
            return 0

        if args.command == "names":
            payload: dict[str, Any] = {"operation": "GetChatNames"}
        elif args.command == "messages":
            payload = {"operation": "GetMessages", "identifier": args.identifier}
        else:
            payload = build_send_payload(
                args.identifier,
                args.content,
                images=args.image,
                audios=args.audio,
                files=args.file,
            )

        with Client(args.url, args.timeout, api_key=args.api_key) as client:
            response = client.request(payload)
            print_json(response)
        return 1 if is_error(response) else 0
    except TimeoutError as error:
        print(f"超时: {error or '等待回复超时'}", file=sys.stderr)
        return 1
    except (ValueError, OSError, WebSocketException) as error:
        print(f"失败: {error}", file=sys.stderr)
        return 1
    except KeyboardInterrupt:
        print("\n已退出", flush=True)
        return 0


if __name__ == "__main__":
    sys.exit(main())
