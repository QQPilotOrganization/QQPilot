## 插件

QQPilot向外暴露 Chat Completion / WebSocket 接口，一般通过拦截并修改请求实现插件的效果。

本地测试连接到 QQPilot 的插件时，可以使用 [mockQQPilot.py](../mockServer/mockQQPilot.py) 模拟 QQPilot 的 WebSocket 服务端，不需要运行 QQ 或 QQPilot。

#### [QQPilot 扩展开发生成器](https://github.com/QQPilotOrganization/QQPilot-extension-development-kit)
一个可以直接跑的 QQPilot 扩展模板

### 第一方插件

#### [qqpilot-dsh-plugin](https://github.com/QQPilotOrganization/qqpilot-dsh-plugin___)
把 QQPilot 的 QQ 消息接入 DeepSeek Harness（DSH）的桥接插件。

<!-- #### [CompletionConnector-For-QQPilot](https://github.com/QQPilotOrganization/CompletionConnector-For-QQPilot)
将 QQPilot Chat Completion API 与 OneBot v11 协议 双向翻译的桥接服务。(不支持Maibot) -->
#### [QQPilot-EasyAudio](https://github.com/QQPilotOrganization/QQPilot-EasyAudio)
 Chat Completion 中转 + TTS 响应改写器。(1.5.21+)

#### [QQPilotAdapterForMaiBot](https://github.com/QQPilotOrganization/QQPilotAdapterForMaiBot)
把 QQPilot 的 OpenAI ChatCompletion 请求接入 MaiBot 的第三方适配器。

#### [astrbot_plugin_qqpilot](https://github.com/QQPilotOrganization/astrbot_plugin_qqpilot)
把 QQPilot（Windows）或 QQPilotLinux-Next 接入 AstrBot 的平台适配器插件。

#### [QQPilot-EasyAudio](https://github.com/QQPilotOrganization/QQPilot-EasyAudio)
给 QQPilot 用的 Chat Completion 中转 + TTS 响应改写器。
### 第三方插件

**¯\\\_( ツ )\_/¯**
修改此文件并提交pr,增加你的插件
