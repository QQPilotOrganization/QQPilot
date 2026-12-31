#!/usr/bin/env python3
"""ws_check.py 的离线自检。

不需要启动 QQPilot 或 QQ：这里用 ``websockets`` 起一个假的 QQPilot WebSocket
服务端，验证客户端的请求、回复、主动推送以及附件编码。

    python ws_selftest.py
"""

from __future__ import annotations

import base64
import json
import sys
import tempfile
import threading
from pathlib import Path

HERE = Path(__file__).resolve().parent
if str(HERE) not in sys.path:
    sys.path.insert(0, str(HERE))

for _stream in (sys.stdout, sys.stderr):
    if hasattr(_stream, "reconfigure"):
        _stream.reconfigure(encoding="utf-8", errors="replace")

from websockets.sync.server import serve

import ws_check

SAMPLE_MESSAGE = {
    "time": "2026-07-12T10:54:54.1300132+08:00",
    "name": "Alice",
    "realName": "Alice",
    "content": "你好",
    "ownByMySelf": False,
    "image": [],
}
SAMPLE_PUSH = {
    "operation": "NewMessage",
    "chatName": "测试群",
    "messages": [SAMPLE_MESSAGE],
}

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


class FakeQQPilot:
    """最小的 QQPilot WebSocket 服务端，用来驱动 ws_check.Client。"""

    def __init__(self, *, push_on_connect: bool = False, required_api_key: str = "") -> None:
        self.push_on_connect = push_on_connect
        self.required_api_key = required_api_key
        self.received: list[dict] = []
        self.server = None
        self.thread: threading.Thread | None = None
        self.port = 0
        self.connected = threading.Event()

    def _handler(self, websocket) -> None:
        self.connected.set()
        if self.push_on_connect:
            websocket.send(json.dumps(SAMPLE_PUSH, ensure_ascii=False))
        try:
            for raw in websocket:
                payload = json.loads(raw)
                self.received.append(payload)
                operation = payload.get("operation")
                if self.required_api_key and payload.get("authorization") != self.required_api_key:
                    reply = {"ok": False, "why": "未验证"}
                elif operation == "GetChatNames":
                    reply = {"chatNames": ["测试群", "文件传输助手"]}
                elif operation == "GetMessages":
                    # 模拟“主动推送期间收到请求”：先推 NewMessage，再回请求结果。
                    websocket.send(json.dumps(SAMPLE_PUSH, ensure_ascii=False))
                    reply = {"ok": True, "messages": [SAMPLE_MESSAGE]}
                elif operation == "SendMessage":
                    reply = {"ok": True}
                else:
                    reply = {"ok": False, "why": f"未知操作: {operation}"}
                websocket.send(json.dumps(reply, ensure_ascii=False))
        except Exception:  # noqa: BLE001 - 测试服务端，客户端断开即可结束
            pass

    def start(self) -> "FakeQQPilot":
        self.server = serve(self._handler, "127.0.0.1", 0, max_size=None)
        self.port = self.server.socket.getsockname()[1]
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()
        return self

    @property
    def url(self) -> str:
        return f"ws://127.0.0.1:{self.port}"

    def stop(self) -> None:
        if self.server is not None:
            self.server.shutdown()
            if self.thread is not None:
                self.thread.join(timeout=3)
            self.server = None


def decode_data_url(value: str) -> tuple[str, bytes]:
    meta, _, body = value.partition(",")
    return meta.removeprefix("data:").removesuffix(";base64"), base64.b64decode(body)


def run_tests() -> None:
    fake = FakeQQPilot().start()
    try:
        with ws_check.Client(fake.url, timeout=3) as client:
            reply = client.request({"operation": "GetChatNames"})
        check(
            reply == {"chatNames": ["测试群", "文件传输助手"]},
            "GetChatNames 回复解析正确",
            repr(reply),
        )
        check(
            fake.received[-1] == {"operation": "GetChatNames"},
            "GetChatNames 请求形状正确",
            repr(fake.received[-1]),
        )

        pushes: list[dict] = []
        with ws_check.Client(fake.url, timeout=3, on_push=pushes.append) as client:
            reply = client.request({"operation": "GetMessages", "identifier": "测试群"})
        check(
            reply.get("ok") is True and reply["messages"][0]["content"] == "你好",
            "GetMessages 回复解析正确",
            repr(reply),
        )
        check(
            fake.received[-1] == {"operation": "GetMessages", "identifier": "测试群"},
            "GetMessages 请求形状正确",
            repr(fake.received[-1]),
        )
        check(
            len(pushes) == 1
            and pushes[0].get("operation") == "NewMessage"
            and pushes[0].get("chatName") == "测试群",
            "请求等待期间先到的 NewMessage 推送被单独处理",
            repr(pushes),
        )

        with tempfile.TemporaryDirectory(prefix="qqpilot-ws-check-") as directory:
            folder = Path(directory)
            image = folder / "test.png"
            audio = folder / "test.wav"
            file = folder / "test.txt"
            image_bytes = b"\x89PNG\r\n\x1a\nmock-image"
            audio_bytes = b"RIFF....WAVEfmt "
            text_bytes = "测试文件\n".encode("utf-8")
            image.write_bytes(image_bytes)
            audio.write_bytes(audio_bytes)
            file.write_bytes(text_bytes)

            payload = ws_check.build_send_payload(
                "测试群",
                "你好",
                images=[image],
                audios=[audio],
                files=[file],
            )
            with ws_check.Client(fake.url, timeout=3) as client:
                reply = client.request(payload)
            sent = fake.received[-1]
            message = sent["messages"][0]
            check(
                reply == {"ok": True}
                and sent.get("operation") == "SendMessage"
                and sent.get("identifier") == "测试群"
                and message.get("content") == "你好",
                "SendMessage 请求与回复正确",
                repr(sent),
            )
            check(
                message["image"][0] == base64.b64encode(image_bytes).decode("ascii")
                and not message["image"][0].startswith("data:"),
                "图片编码为裸 base64",
            )
            audio_mime, decoded_audio = decode_data_url(message["audios"][0])
            file_mime, decoded_file = decode_data_url(message["files"][0])
            check(
                audio_mime.startswith("audio/")
                and decoded_audio == audio_bytes
                and file_mime == "text/plain"
                and decoded_file == text_bytes,
                "音频/文件编码为 data URL 且内容一致",
                f"audio={audio_mime}, file={file_mime}",
            )

        with ws_check.Client(fake.url, timeout=3) as client:
            reply = client.request({"operation": "NotAnOperation"})
        check(
            ws_check.is_error(reply) and "未知操作" in reply.get("why", ""),
            "错误回复识别为失败",
            repr(reply),
        )
    finally:
        fake.stop()

    # listen 单独起一个“连接后马上推一条”的服务端。
    fake_listen = FakeQQPilot(push_on_connect=True).start()
    try:
        pushes = []
        with ws_check.Client(fake_listen.url, timeout=3, on_push=pushes.append) as client:
            count = client.listen(seconds=0.3)
        check(
            count == 1 and pushes and pushes[0].get("operation") == "NewMessage",
            "listen 收到并打印主动推送",
            f"count={count}, pushes={pushes!r}",
        )
    finally:
        fake_listen.stop()

    fake_auth = FakeQQPilot(required_api_key="secret").start()
    try:
        with ws_check.Client(fake_auth.url, timeout=3) as client:
            reply = client.request({"operation": "GetChatNames"})
        check(
            ws_check.is_error(reply) and reply.get("why") == "未验证",
            "缺少 authorization 返回未验证",
            repr(reply),
        )
        with ws_check.Client(fake_auth.url, timeout=3, api_key="wrong") as client:
            reply = client.request({"operation": "GetChatNames"})
        check(
            ws_check.is_error(reply) and reply.get("why") == "未验证",
            "错误的 authorization 返回未验证",
            repr(reply),
        )
        with ws_check.Client(fake_auth.url, timeout=3, api_key="secret") as client:
            reply = client.request({"operation": "GetChatNames"})
        check(
            reply == {"chatNames": ["测试群", "文件传输助手"]},
            "正确的 authorization 通过鉴权",
            repr(reply),
        )
        check(
            fake_auth.received[-1].get("authorization") == "secret",
            "客户端发送 authorization 字段",
            repr(fake_auth.received[-1]),
        )
    finally:
        fake_auth.stop()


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
