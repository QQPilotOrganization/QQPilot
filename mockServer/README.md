# mockServer

QQPilot 的假 LLM 服务，用来测"模型回复里带**图片 / 音频 / 文件**"这条链路。
HTTP 假 LLM 服务只用 Python 标准库，不用装包、不联网；另带一个 WebSocket 测试客户端，
用来测试 QQPilot 的 WebSocket 模式（需要 `websockets` 包）。

```
mockServer/
  mockServer.py   服务本体
  selftest.py     自检（起服务、跑一遍所有链路、校验 png/wav 合不合法）
  mockQQPilot.py  假 QQPilot WebSocket 服务端（测试连接到 QQPilot 的插件）
  mockQQPilot_selftest.py  mockQQPilot 自检
  ws_check.py     QQPilot WebSocket 测试客户端
  ws_selftest.py  WebSocket 客户端离线自检（内置假 QQPilot 服务端）
```

## 启动

```powershell
python mockServer.py                       # 127.0.0.1:8000，mixed 模式
python mockServer.py --port 9000           # 换端口
python mockServer.py --mode b64            # 附件全用 data URL
python mockServer.py --count 2             # 每类两个附件
python mockServer.py --delay 1.5           # 每次请求慢 1.5 秒
python mockServer.py --media-dir .\media   # 用自己准备的 png/wav/txt 当附件
```

启动后它会把要填的 `config.ini` 和一条 `curl` 自测命令直接打出来。

## 参数

| 参数 | 默认 | 说明 |
|---|---|---|
| `--host` | `127.0.0.1` | 监听地址 |
| `--port` | `8000` | 监听端口 |
| `--mode` | `mixed` | `url` / `b64` / `mixed`，见下表 |
| `--count` | `1` | 每类给几个附件（不够就重复用同一个文件） |
| `--content` | 一句测试文本 | 回复正文 |
| `--delay` | `0` | 每次请求延迟秒数，用来模拟慢服务 |
| `--media-dir` | 无 | 用这个目录里的文件当附件，而不是现场生成 |

三种模式对应的客户端行为：

| `--mode` | 图片 | 音频 | 文件 | 测什么 |
|---|---|---|---|---|
| `url` | `http://` 链接 | 链接 | 链接 | qqpilot5 的**下载**（要求 `remote_images/audios/files = true`） |
| `b64` | `data:` URL | data URL | data URL | 纯本地解码，不碰网络 |
| `mixed` | 链接 | data URL | data URL | 一次把两条路都走一遍（默认） |

把对应开关关掉（`remote_*=false`）时，`url` 模式下 qqpilot5 会打印
"对应的 remote_\* 开关没开，已跳过远程链接"，正好用来验证开关。

## 接口

| 方法 | 路径 | 说明 |
|---|---|---|
| POST | `/v1/chat/completions` | OpenAI 兼容回复（qqpilot5 默认） |
| POST | `/api/chat` | Ollama 形状（`forceollamaapi=true` 时） |
| GET | `/media/test.png` 等 | 附件本体（`Content-Type` 正确，可用来单独测下载） |
| GET | `/` | 说明页：当前模式、附件映射、要填的配置 |

回复里附件的形状（`kind` = `image` / `audio` / `file`）：

```json
{ "image_url": { "url": "http://127.0.0.1:8000/media/test.png" } }
{ "audio_url": { "url": "data:audio/wav;base64,..." } }
{ "file_url":  { "url": "data:text/plain;base64,..." } }
```

生成的文件都很小（48x48 PNG、0.3 秒 22.05kHz WAV、一小段 txt），
所以就算走 base64 也不会把日志刷爆。

## 接到 qqpilot5 上

把 `releaseBuild\1.5.21 x64\data\config.ini` 里这几项改成：

```ini
modelname = mock
server_url = http://127.0.0.1:8000/v1
forceollamaapi = false
```

然后跑 `qqpilot5.exe`：它每轮取到的新消息都会发到这个假服务，
回复里带的图片/音频/文件应该依次被上传到 QQ 聊天窗口（图片 → 文件 → 音频）。

> `server_url` 不要带 `/chat/completions`，客户端会自己拼。
> 用 Ollama 形状的话把 `forceollamaapi` 设成 `true`，`server_url` 填 `http://127.0.0.1:8000`
> （它只走 `/api/chat`，而且不会下发附件）。

## 自检

```powershell
python selftest.py            # 76 项检查，覆盖三种模式 + Ollama + 媒体文件合法性
python selftest.py --quick    # 只跑 mixed
.\.venv\Scripts\python.exe ws_selftest.py   # WebSocket 客户端离线自检，14 项检查
.\.venv\Scripts\python.exe mockQQPilot_selftest.py   # mockQQPilot 自检，13 项检查
```

它会在随机端口起一个临时实例，检查：

* `GET /` 说明页的字段
* 三种模式下 `images/audios/files` 的字段形状（`{kind}_url.url`）
* 每个附件该是 `http://` 还是 `data:`（跟模式一致）
* `--count 2` 真的给了两个
* `--delay 0.5` 真的慢了
* `/media/test.png` 的每个 PNG chunk CRC 都对、尺寸 48x48
* `/media/test.wav` 是合法 RIFF/WAVE、22.05kHz/16bit

`ws_selftest.py` 不需要启动 QQPilot 或 QQ：它在本地随机端口起一个假 QQPilot WebSocket
服务端，验证 `ws_check.py` 的请求形状、回复解析、等待回复期间先到的 `NewMessage`
推送、`SendMessage` 的附件编码、`listen` 以及 `authorization` 鉴权。WebSocket 客户端使用 `websockets`
（当前 `.venv` 已安装 17.4；新建环境时先 `pip install websockets`）。

## mockQQPilot：测试连接到 QQPilot 的插件

`mockQQPilot.py` 是一个独立的假 QQPilot WebSocket 服务端，不需要运行 QQ 或 QQPilot。
把其他框架的 QQPilot 插件/桥接插件的 WebSocket 地址指向它，就可以测试收消息、发消息和鉴权：

```powershell
.\.venv\Scripts\python.exe mockQQPilot.py
.\.venv\Scripts\python.exe mockQQPilot.py --port 9000 --api-key secret
.\.venv\Scripts\python.exe mockQQPilot.py --chats 测试群 工作群 --self-name neko
```

默认监听 `ws://127.0.0.1:8765`，预置聊天为 `测试群`、`文件传输助手`。启动后可以在控制台输入：

| 命令 | 说明 |
|---|---|
| `push <聊天名> <内容>` | 模拟 QQ 收到一条新消息，向已鉴权客户端推送 `NewMessage`（发送者默认 `Alice`） |
| `pushfrom <聊天名> <发送者> <内容>` | 同上，但指定发送者昵称 |
| `chats` / `history [聊天名]` | 查看聊天列表 / 聊天历史 JSON |
| `sent` | 查看插件通过 `SendMessage` 发来的消息 |
| `reset` / `help` / `quit` | 清空历史和发送记录 / 帮助 / 退出 |

插件通过 `SendMessage` 发来的消息会返回 `{"ok":true}`，追加到聊天历史并打印在控制台。
设置 `--api-key`（或环境变量 `QQPILOT_LLM_API_KEY`）时，请求必须带正确的 `authorization`，
未鉴权连接不会收到 `NewMessage` 推送；不设置时所有连接都可以使用。

也可以在 Python 测试代码里直接导入：

```python
from mockQQPilot import MockQQPilot

with MockQQPilot(port=0, api_key="secret") as server:
    # 让插件连接 server.url
    server.push_incoming("测试群", "你好", sender="Alice")
    print(server.sent_messages)
```

## 测试 QQPilot 的 WebSocket 模式

先把 QQPilot 的 `config.ini` 设成：

```ini
server_url = websocket
websocket_port = 8765
accessibility_tree = true
```

启动 QQPilot 后，在 `mockServer` 目录运行（`.venv` 里已装好 `websockets`；如果已经
激活虚拟环境或用全局 Python 安装了它，把下面的解释器换成 `python` 即可）：

```powershell
.\.venv\Scripts\python.exe ws_check.py names
.\.venv\Scripts\python.exe ws_check.py messages "112341234345345"
.\.venv\Scripts\python.exe ws_check.py send "112341234345345" "你好" --image x64\test1.png --file x64\test1.txt
.\.venv\Scripts\python.exe ws_check.py listen
```

默认连接 `ws://127.0.0.1:8765`，换端口用 `--url ws://127.0.0.1:9000`。各命令对应
[`documentation/websocketAPI.md`](../documentation/websocketAPI.md) 里的操作：

| 命令 | 发送的 operation | 说明 |
|---|---|---|
| `names` | `GetChatNames` | 打印聊天名称列表 |
| `messages <聊天名>` | `GetMessages` | 打印聊天记录 |
| `send <聊天名> [正文]` | `SendMessage` | 正文可省略；附件用 `--image` / `--audio` / `--file`，可重复 |
| `listen [--seconds N]` | 先发 `GetChatNames` 鉴权 | 鉴权后接收并打印 `NewMessage` 主动推送，`N=0` 时直到 Ctrl+C |

`send` 至少要有正文或一个附件才会发请求。图片按协议发裸 base64，音频和文件发
data URL。等待 `GetMessages` / `SendMessage` 回复时如果先收到 `NewMessage` 推送，
`ws_check.py` 会把推送打印出来再继续等回复；等待秒数用 `--timeout` 调整（默认 15）。

如果 QQPilot 的 `config.ini` 设置了 `api_key`（或开启了 `api_key_in_env`），客户端请求需要
带上同一个密钥：

```powershell
.\.venv\Scripts\python.exe ws_check.py --api-key "你的 api_key" names
.\.venv\Scripts\python.exe ws_check.py --api-key "你的 api_key" listen
```

也可以设置环境变量 `QQPILOT_LLM_API_KEY`，`ws_check.py` 会自动作为 `--api-key` 的默认值。
设置密钥后，连接要先发送一条鉴权通过的请求（`listen` 会自动发一条 `GetChatNames`）才会收到
`NewMessage` 推送；密钥错误或缺失时返回 `{"ok":false,"why":"未验证"}`。

## 自己准备附件

```powershell
mkdir media
copy 你的图片.png media\image1.png
copy 你的录音.wav media\audio1.wav
python mockServer.py --media-dir .\media
```

`--media-dir` 模式下不会生成 test.png/test.wav，而是按扩展名从目录里挑
（`image*` / `audio*` / `file*` 前缀优先，否则按 `.png` `.wav` `.txt` 这类后缀）。
想测"音频能不能真的放出来"，就放一个能听出来的 wav 进去。

> 注意 `--mode b64` 会把整个文件读进内存再 base64：目录里有几十 MB 的 wav 时，
> 响应会非常大（比如 21MB 的 wav → 约 28MB 的 JSON）。这种时候用 `--mode url`，
> 让客户端去 `/media/<名字>` 下载。
