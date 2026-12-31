### QQPilot Chat Completion 兼容接口(Chalcopyrite API v1.0)
在 自定义 模式下启用 发送时是完整的Chat Completion API接口，接受时支持更多选项

#### 发送

发送类似的
```json
{
  "model": "config.ini的modelname",
  "messages": [
    {
      "role": "system",
      "content": "system.txt"
    },
    {
      "role": "user",
      "content": [
        {
          "type": "text",
          "content": "[time]\n11-09 20:19:59 \n\n [username] \n Username1 \n\n [content] \n免费的deepseek API key： sk-kfccrazythursdayvivo50yuan\n"

        },
        {
          "type": "image_url",
          "image_url": {
            "url": "https://example.com/image.jpg"
          }
        }
      ]
    },
    {
      "role": "assistant",
      "content": "Assistant字段依赖于config.ini的name判断或者启用无障碍树后自动读取"
      
    },
    {
      "role": "user",
      "content": "[time]\n11-09 20:41:13 \n\n [username] \n Username1 \n\n [content] \n [凑近]\n"
    },
    {
      "role": "assistant",
      "content": [
        {
          "type": "text",
          "content": "干嘛"
        },
        {
          "type": "image_url",
          "image_url": {
            "url": "https://example.com/image2.jpg"
          }
        }
      ]
    },
    {
      "role": "user",
      "content": "[time]\n11-09 20:46:13 \n\n [username] \n Username2 \n\n [content] \n @neko big胆，群里禁止乞讨\n"
    }
  ],
  "stream": false
}
```


#### 接收

```json
{
  "id": "12345678",
  "object": "chat.completion",
  "created": 1795597511,
  "model": "a",
  以上的部分并不会检查
  "choices": [
    {
      "index": 0,
      "message": {
        "role": "assistant",
        "content": "这里是会被发送出去的消息。",
        "images": [
          { "image_url": { "url": "可以填写图片的远程URL，或者base64，需要开启下载远程图片，支持多个图片" } },
          { "image_url": { "url": "http://127.0.0.1:8000/media/test2.png" } }
        ],
        "audios": [{ "audio_url": { "url": "与上面同理，需要开启下载远程音频，音频会通过录音功能+立体声混音录制成语音消息。" } }],
        "files": [{ "file_url": { "url": "与上面同理，需要开启下载远程文件" } }]
      },
      "finish_reason": "stop"
    }
  ],
  "usage": { "prompt_tokens": 12, "completion_tokens": 34, "total_tokens": 46 }会用于增加token用量
}
```