##  QQPilot Websocket API
**Websocket API目前不可用 : 实现方案有重大缺陷。**
QQPilot提供一个websocket服务器等待连接。

获取聊天标识符


发送
```json
{
    "operation":"GetChatIdentifier"
}
```
获得
```json
{
    "identifier":["112341234345345","24345366"]
}
```
聊天标识符不是群聊名称。但是和群聊名称一样用来区分群聊。

收取消息
QQPilot发送
```json
{
    "operation":"NewMessage",
    "identifier":"112341234345345",
    "messages":[{
        "time":"2026-07-12T10:54:54.1300132+08:00",
        "name":"（用户名）",
        "content":"你好",
        "ownByMySelf":false,
        "image":["一般是base64"]  
    }]
}
```
提示
你每一次收到的消息messages可能与上一次的消息有messages有重复。QQPilot不做去重。

发送消息:
发送
```json
{
    "operation":"SendMessage",
    "identifier":"112341234345345",
    "messages":[{
        "content":"你好",
        "image":["一般是base64"]  ,
        "audios": ["data:audio/wav;base64,UkK...." ],
        "files": ["data:text/plain;base64,AAAA"]
    }...]
}
返回
```json
{
    "ok":true
}
```

获取消息
```json
{
    "operation":"GetMessage",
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
出错了
```json
{
    "ok":false,
    "why":"不存在的群聊" / "未提取到消息"  / ...
}
```