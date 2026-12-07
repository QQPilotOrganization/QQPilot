## getChatName2
适用于Windows8.1+和没有或无法安装OCR功能的提取聊天名称的工具。

你**额外**需要getChatName.ini:

```ini
[general]
modelName=AnyOCR
serverUrl=AnyUrl
apiKey=Key
api=cc
```

>apiKey设置为`!INENV!`后程序会从`GET_CHAT_NAME_API_KEY`环境变量获取API-Key

### `api`：OCR后端选择

| `api`      | 说明                                                                     |
| ---------- | ------------------------------------------------------------------------ |
| `cc`（默认）(推荐)| OpenAI 兼容的 Chat Completion 接口，把截图发给多模态模型，让它读出群名。 使用llama.cpp等工具可以实现本地调用。|
| `umiocr`   | 本机 [Umi-OCR](https://github.com/hiroi-sora/Umi-OCR) 的 HTTP 接口。      |


不写 `api` 时按 `cc` 处理（兼容老配置）。

#### 用 Umi-OCR 时

Umi-OCR 要在「全局设置 → 通用」里开启 **HTTP 服务**，默认端口 `1224`。

![alt text](image.png)

```ini
[general]
serverUrl=http://localhost:1224
api=umiocr
```

- `modelName`、`apiKey` 用不到，可以整条省略。
- `serverUrl` 也可以直接写全 `http://localhost:1224/api/ocr`。
- 可选 `ocrLanguage` 指定语言/模型库，不写就用 Umi-OCR 自己的默认值。
  注意两个引擎的取值不一样，以 `GET {serverUrl}/api/ocr/get_options` 的
  `ocr.language.optionsList` 为准：

```ini
[general]
serverUrl=http://localhost:1225
api=umiocr
ocrLanguage=简体中文
```

> 识别接口的字段说明见 [api_ocr.md](https://github.com/hiroi-sora/Umi-OCR/blob/main/docs/http/api_ocr.md)。
