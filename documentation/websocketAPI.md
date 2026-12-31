##  QQPilot Websocket API (Malachite API)(1.5.21+ / v1.0.1)

QQPilot提供一个WebSocket服务器等待连接：在“模型与接口”页把“服务器”选为 WebSocket（即配置 `server_url = websocket`）后启用，默认监听 `ws://127.0.0.1:8765`（端口由 `config.ini` 的 `websocket_port` 设置）。WebSocket 模式需要**启用“启用无障碍树”**，否则程序会退出。

WebSocket 模式下 QQPilot 不再调用 LLM 自动回复：空闲时会扫描未读会话、读取消息、退出会话，并把读取到的消息以 `NewMessage` 主动推送给所有已通过鉴权的客户端（没有设置 `api_key` 时为所有已连接客户端）。收到 `SendMessage` / `GetMessages` 等需要操作 QQ 界面的请求时，会等当前这一轮推送结束（退出会话）后再处理；格式错误或未知 `operation` 会直接返回 `ok:false`。

所有API都需要使用填写在`api_key`(或者开启环境变量读取)的值作为`authorization`字段鉴权。如果没有设置`api_key`，则不会验证。
设置 `api_key` 时，新连接需要先发送一条带有正确 `authorization` 的请求（例如 `GetChatNames`）完成鉴权，之后才会收到 `NewMessage` 主动推送；未通过鉴权的请求返回 `{"ok":false,"why":"未验证"}`。服务端主动推送的 `NewMessage` 也会带上 `authorization` 字段。

### 获取所有聊天名称

发送
```json
{
    "operation":"GetChatNames",
    "authorization":"api_key"
}
```
获得
```json
{
    "chatNames":["112341234345345","24345366"]
}
```


### 收取消息
QQPilot**主动**发送
```json
{
    "operation":"NewMessage",
    "authorization":"api_key",
    "chatName":"112341234345345",
    "messages":[{
        "time":"2026-07-12T10:54:54.1300132+08:00",
        "name":"（用户名）",
        "realName":"(真实用户名，开启尽所能提供聊天内的用户名功能后才可用，否则name字段永远为realName字段值)"
        "content":"你好",
        "ownByMySelf":false,
        "image":["一般是base64"]  
    }]
}
```
>提示
>你每一次收到的消息messages可能与上一次的消息有messages有重复。QQPilot不做去重。

### 发送消息:
发送
```json
{
    "operation":"SendMessage",
    "authorization":"api_key",
    "identifier":"112341234345345",
    "messages":[{
        "content":"你好",
        "image":["一般是base64"]  ,
        "audios": ["data:audio/wav;base64,UkK...." ],
        "files": ["data:text/plain;base64,AAAA"]
    }...]
}
```
**朝原本无障碍树中不可点击的聊天中发消息会失败。**
>只会在当前无障碍树已有的会话中查找聊天名称，不会为了查找自动滚动会话列表；
>发送/读取完成后也不会自动滚回会话列表顶端。

返回
```json
{
    "ok":true
}
```

### 从一个聊天中获取消息
```json
{
    "operation":"GetMessages",
    "authorization":"api_key",
    "identifier":"112341234345345",
}
```
返回
```json
{
    "ok":true
    "messages":[{
        "content":"你好",
        "image":["一般是base64"]  ,
        "audios": ["data:audio/wav;base64,UkK...." ],
        "files": ["data:text/plain;base64,AAAA"]
    }...]
}

```
**QQPilot不做去重。**


### 出错了
```json
{
    "ok":false,
    "why":"未验证" / "不存在的群聊" / "未提取到消息"  / ...
}
```
