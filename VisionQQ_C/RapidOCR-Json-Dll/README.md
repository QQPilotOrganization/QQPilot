# RapidOCR-json-Dll
修改自[RapidOCR-json](https://github.com/hiroi-sora/RapidOCR-json),提供了C/C++的dll导出。

`QQPilot\DLC\1x64\getChatName2\models`只提供了一组模型,更完整的模型 -> https://github.com/hiroi-sora/RapidOCR-json/blob/main/models.7z

## 1. 快速开始（VS 2026 · C DLL）

### 1.1 环境

- Visual Studio 2026（含“使用 C++ 的桌面开发”工作负载，MSVC v145 工具集）
- 依赖库已随仓库提供，请自行解压：
  - `onnxruntime-static.7z` -> `onnxruntime-static`（ONNX Runtime 静态库）
  - `opencv-static.7z` -> `opencv-static`（OpenCV 4.6.0 静态库，vc16 版本）

### 1.2 编译

1. 双击打开 `RapidOCR-json.sln`。
2. 顶部配置选择 `Release` + `x64`。
3. `生成 → 生成解决方案`（Ctrl+Shift+B）。
4. 产物：`build/bin/Release/RapidOCR-json.dll`（导入库 `RapidOCR-json.lib`）。

> Debug 配置同样可用，但因为预编译的 ONNX/OpenCV 静态库只有 Release 版，
> Debug 配置也使用 Release CRT（/MT），仅关闭优化并生成 PDB。发布请用 Release。

### 1.3 接口一览（`cpp/include/RapidOcrApi.h`）

```c
int  OCRInit(detPath, clsPath, recPath, keysPath, numThreads);   // 1 成功 / 0 失败
int  SimpleOCRBegin(imagePath, &seq);                            // 只需图片路径
int  OCRBegin(imagePath, &param, &seq);                          // 图片路径 + 参数
int  OCRStatus(seq);                                             // 状态码 code
const char* OCRNext(seq, index);                                 // 第 index 条文本
void OCREnd(seq);                                                // 释放序列
```

完整接口：

| 接口 | 说明 |
| --- | --- |
| `int OCRInit(det, cls, rec, keys, threads)` | 初始化进程内默认引擎，返回 1/0 |
| `OCR_ENGINE OCRCreateEngine(...)` | 创建独立引擎，返回句柄，失败 NULL |
| `void OCRDestroyEngine(engine)` | 销毁自建引擎 |
| `int OCRSetDefaultEngine(engine)` / `OCRGetDefaultEngine()` | 切换/获取默认引擎 |
| `int OCRBegin(path, param, &seq)` | 默认引擎 + 完整参数识别，返回条数，`-1` 失败 |
| `int SimpleOCRBegin(path, &seq)` | 默认引擎 + 默认参数识别，返回条数，`-1` 失败 |
| `int OCRBeginEx(engine, path, param, &seq)` | 指定引擎识别 |
| `int SimpleOCRBeginEx(engine, path, &seq)` | 指定引擎 + 默认参数识别 |
| `int OCRStatus(seq)` | 状态码：`100` 成功 / `101` 无文字 / `2xx`、`3xx` 错误 |
| `const char* OCRMessage(seq)` | 错误描述（UTF-8） |
| `int OCRCount(seq)` | 结果条数 |
| `const char* OCRNext(seq, i)` | 第 i 条文本（0 基），越界返回 NULL |
| `int OCRNextItem(seq, i, &item)` | 文本 + 置信度 + 包围盒 + 角度 |
| `const char* OCRJson(seq)` | 整份结果 JSON（格式与命令行版一致） |
| `void OCREnd(seq)` | 释放序列及其文本 |
| `void OCRParamInit(&param)` | 填充默认识别参数 |

状态码：

| code | 含义 |
| --- | --- |
| 100 | 成功，识别到文字 |
| 101 | 成功，图片中无文字 |
| 102 | 引擎未初始化 |
| 103 | 参数非法 |
| 200 / 201 / 202 / 203 | 路径不存在 / 路径编码转换失败 / 文件打开失败 / 图片解码失败 |
| 299 | 未知异常 |
| 300 / 301 | base64 解码失败 / base64 图片解码失败 |

### 1.4 C++ 调用（推荐：直接当类用）

DLL 额外导出一组 C++ 接口，配合 header-only 封装类，可以直接按对象使用，
不需要自己写 `OCR_Begin / OCRNext / OCREnd` 那套流程：

```cpp
#include "RapidOcrApi.hpp"

rapidocr::Engine ocr("models/ch_PP-OCRv3_det_infer.onnx",
                     "models/ch_ppocr_mobile_v2.0_cls_infer.onnx",
                     "models/ch_PP-OCRv3_rec_infer.onnx",
                     "models/ppocr_keys_v1.txt", 4);
if (!ocr) return 1;                       // 加载模型失败

rapidocr::Result r = ocr.detect("test.png");
if (r.failed()) {                          // 200 路径不存在 / 203 解码失败 ...
    printf("code=%d msg=%s\n", r.code, r.message.c_str());
    return 2;
}
for (const auto &item : r.items) {         // std::vector<TextItem>，值语义、可拷贝
    printf("[%.3f] %s\n", item.score, item.text.c_str());
}
// r.json 里是完整 JSON；ocr.detect(path, &param) 支持自定义参数
```

文件：

| 文件 | 作用 |
| --- | --- |
| `include/RapidOcrCppApi.h` | DLL 导出的纯虚接口 `rapidocr::IRapidOcr` / `IRapidOcrResult` + 工厂 `RapidOcrCreate` |
| `include/RapidOcrApi.hpp` | header-only 封装类 `rapidocr::Engine` / `Result` / `TextItem`，内部就是调上面的接口 |
| `samples/cpp_demo.cpp` | 示例程序（CMake 加 `-DOCR_BUILD_CPP_DEMO=ON` 可编译） |


- 内存全部在 DLL 内分配、DLL 内释放（`release()` 走虚函数，在 DLL 里 `delete`）；
- 宿主侧要用 `std::string` 就在自己的模块里构造，互不越界；
- 只要求 **MSVC 系编译器**（cl / clang-cl）；MinGW/GCC 的虚表 ABI 不同，不能用这一组接口，
  但可以照常使用 C 接口。


### 1.5 C 调用示例

```c
#include <stdio.h>
#include "RapidOcrApi.h"

int main(void) {
    if (!OCRInit("models/ch_PP-OCRv3_det_infer.onnx",
                 "models/ch_ppocr_mobile_v2.0_cls_infer.onnx",
                 "models/ch_PP-OCRv3_rec_infer.onnx",
                 "models/ppocr_keys_v1.txt", 4)) {
        printf("init failed\n");
        return 1;
    }

    OCR_SEQ seq = NULL;
    int count = SimpleOCRBegin("test.png", &seq);   /* -1 表示失败 */
    if (count < 0) {
        printf("code=%d msg=%s\n", OCRStatus(seq), OCRMessage(seq));
    } else {
        for (int i = 0; i < count; ++i)
            printf("%s\n", OCRNext(seq, i));
    }
    OCREnd(seq);   /* 必须释放 */
    return 0;
}
```

Python 调用示例见 `samples/test_api.py`（ctypes，无第三方依赖）。

### 1.6 多程序 / 多线程

- **多程序**：每个进程独立加载 DLL、独立初始化引擎，互不影响（模型文件只读）。
- **同进程多线程**：同一引擎内部对识别加锁，多个线程共用默认引擎是安全的，但会串行执行。
  需要真正并行时，用 `OCRCreateEngine` 建多个引擎（各自独立 ONNX Session），
  再用 `OCRBeginEx` 分发到不同引擎。
- 每个序列 `OCR_SEQ` 只属于一次调用，不可跨线程共享；`OCRNext` 返回的指针在 `OCREnd` 前有效。

### 1.7 已知限制

- 路径参数为 **UTF-8** 编码。
- DLL 使用静态 CRT（/MT），宿主程序可任意使用其它 CRT 版本，无需附带 VC 运行库。
- 输出为 UTF-8；Windows 控制台默认 GBK，打印前可调用 `SetConsoleOutputCP(CP_UTF8)`。