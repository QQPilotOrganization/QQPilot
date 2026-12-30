##  QQPilot Websocket API

QQPilot提供一个websocket服务器等待连接。

获取所有聊天名称


发送
```json
{
    "operation":"GetChatNames"
}
```
获得
```json
{
    "chatNames":["112341234345345","24345366"]
}
```


收取消息
QQPilot发送
```json
{
    "operation":"NewMessage",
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
朝原本无障碍树中不可点击的聊天中发消息时，程序会在聊天列表处自动向下滚动，发送完成消息后，自动再次滚动至顶端。
返回
```json
{
    "ok":true
}
```

从一个聊天中获取消息
```json
{
    "operation":"GetMessages",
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
QQPilot不做去重。
```

出错了
```json
{
    "ok":false,
    "why":"不存在的群聊" / "未提取到消息"  / ...
}
```