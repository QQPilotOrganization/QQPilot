## 安装

### ⚠️ 使用限制 / 提示

- 需图形界面，不支持服务器/远程桌面无头模式


- 使用时会**占用鼠标和键盘**，推荐试用后，使用旧的计算机部署。

>[!info] 如果只有一台计算机，并且还希望在运行时使用别的程序，推荐:
> - [VirtualDesktopRDP](https://github.com/Na2Cr2O7/VirtualDesktopRDP) 基于RDP的虚拟桌面。无需虚拟机，低占用。
>  - [虚拟机](../InstallVM/readme.md) 适用于性能较好的计算机。


- 对 **屏幕分辨率** 和 **DPI 缩放比例** 敏感（推荐设置为 **100% ~ 175%**）  
- QQ 主窗口必须 **可见且未最小化**（不可被其他窗口遮挡）


### 步骤 1：下载项目


 - 前往 [Releases 页面](https://github.com/QQPilotOrganization/QQPilot/releases) 下载最新压缩包并解压。
 解压后大小<10M.


 - 1.5.19以下的版本， 确保已经安装[.NET10](https://dotnet.microsoft.com/en-us/download/dotnet/thank-you/sdk-10.0.203-windows-x64-installer)。

 - 你可以下载附加组件(`DLC.7z`)
    - get_chat_name :使用WindowsOCR（Windows 10 1507+ 读取当前聊天名称。应与具有电脑操控权限的Agent使用。
    - get_chat_name2:使用远程ChatCompletion API、本机Umi-OCR或自带的RapidOCR(DLL)读取当前聊天名称。支持Windows 8.1+。应与具有电脑操控权限的Agent使用。

 - 安装[QQ](https://im.qq.com/index/#/)

 ### 步骤 2：配置用于回复的模型
确保你已经拥有API提供商的API-Key或者配置了本地模型。

QQPilot只支持Ollama API 或者Chat Completion API。


安装 [Ollama](https://ollama.com/) 并拉取模型：

```bash
# 推荐主力模型（9B，性能与效果平衡）
ollama pull qwen3.5:9b

# 低配设备可选（1B，轻量快速）
ollama pull minicpm-v4.7:1b
```

* 可以在虚拟机上使用宿主机的Ollama，详情见[教程](../useollamainVM/useOllamainVM.md)


#### 启动QQ并登录机器人账号并配置

| 设置项             |                    |
|--------------------|---------------------------|
| **发送消息**          | **Ctrl+Enter**             |
| 联系人面板宽度     | 拖动至**最窄**             |
|(1.5.21-)主题|**浅色主题**|

> 🔍 QQPilot 通过 UI 坐标识别消息，使用模板匹配寻找按钮。任何界面变动都可能导致识别失败。

### 步骤 3：初始化设置

运行 `菜单.exe` 

![menu2](../assets/menu2.png)

并打开 `设置` 配置。
![alt text](../assets/option2.png)


#### [各配置项用法](options.md)


### 步骤4、启动

 - （可选）将自定义表情包放入 `.\Images` 文件夹 

 - **确保 QQ 主窗口始终可见（不要最小化或遮挡）**  

 - ****运行时请勿移动鼠标！！！！！****
 - ****运行时请勿移动鼠标！！！！！****
 - ****运行时请勿移动鼠标！！！！！****

在`菜单.exe`中选择`启动QQPilot`。
 - 程序将自动监控未读消息并智能回复

 
* 如果出现这种情况你可能需要**管理员身份运行**
![alt text](image-2.png)

正常运行时应该如下
![alt text](../assets/running.png)

### *开启音频功能 (可选，不开启无法上传音频)
QQPilot依赖于虚拟麦克风，将系统内声音转入麦克风实现音频输入。
一般情况下，可以使用**windows立体声混音**实现

Windows 11(右键右下角声音图标 -> 声音设置 -> 更多声音设置 -> 录制) Windows 10 / 8.1(右键右下角声音图标 -> 录音设备)-> 立体声混音 -> 双击后 设置"设备用法" 使用此设备(启用) -> 侦听 -> **关闭侦听此设备**

在QQ设置里,将麦克风设置为**立体声混音(Stereo Mix)**
![alt text](image-3.png)

使用时可以关闭声音。

#### Windows 11
请确定已经打开麦克风使用权限。

如果不存在**立体声混音**设备，可以使用[https://vb-audio.com/Cable/](https://vb-audio.com/Cable/) 免费

