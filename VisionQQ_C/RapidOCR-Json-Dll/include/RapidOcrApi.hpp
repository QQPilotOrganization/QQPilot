/*
 * RapidOCR-json C++ 封装类（header-only）
 * ------------------------------------------------------------------
 * 目标：让 C++ 调用方像用本地类一样使用 DLL：
 *
 *   #include "RapidOcrApi.hpp"
 *
 *   rapidocr::Engine ocr("models/det.onnx", "models/cls.onnx",
 *                        "models/rec.onnx", "models/keys.txt", 4);
 *   if (!ocr) { ... }
 *   rapidocr::Result r = ocr.detect("test.png");
 *   for (const auto& item : r.items) std::cout << item.text << "\n";
 *
 * 实现说明：
 *   - 所有 ABI 敏感的东西（字符串、vector）都在调用方模块内构造，
 *     通过 IRapidOcr / IRapidOcrResult 只传递 int / float / const char*，
 *     因此宿主使用 /MD 或 /MT、不同 STL 版本都不会出现跨堆释放问题。
 *   - 本头文件是纯 inline 实现，任何 MSVC 系 C++14 及以上编译器都能用。
 */

#ifndef RAPIDOCR_API_HPP
#define RAPIDOCR_API_HPP

#include <array>
#include <string>
#include <utility>
#include <vector>

#include "RapidOcrApi.h"
#include "RapidOcrCppApi.h"

namespace rapidocr {

/* 单条识别结果（值语义，随 Result 一起拷贝/移动，安全跨线程） */
struct TextItem {
    std::string text;
    float score = 0.0f;     /* 平均字符置信度 */
    float boxScore = 0.0f;  /* 文字框置信度 */
    std::array<int, 8> box{{0, 0, 0, 0, 0, 0, 0, 0}}; /* x0,y0,x1,y1,x2,y2,x3,y3 */
    int angleIndex = 0;     /* 0 正常，1 旋转 180 度 */
};

/* 一次识别的完整结果 */
struct Result {
    int code = OCR_CODE_ERR_UNKNOWN; /* 状态码，同 OCRStatus */
    std::string message;             /* 错误描述 */
    std::vector<TextItem> items;     /* 识别到的文本 */
    std::string json;                /* 完整 JSON，格式与命令行版一致 */

    bool ok() const { return code == OCR_CODE_OK; }
    bool noText() const { return code == OCR_CODE_OK_NONE; }
    bool failed() const { return code != OCR_CODE_OK && code != OCR_CODE_OK_NONE; }
    explicit operator bool() const { return !failed(); }
};

/* 引擎封装。析构自动释放；可移动，不可拷贝。 */
class Engine {
public:
    Engine() = default;

    Engine(const char *detModelPath, const char *clsModelPath, const char *recModelPath,
           const char *keysPath, int numThreads = 4) {
        init(detModelPath, clsModelPath, recModelPath, keysPath, numThreads);
    }

    Engine(const Engine &) = delete;
    Engine &operator=(const Engine &) = delete;

    Engine(Engine &&other) noexcept : impl_(other.impl_) { other.impl_ = nullptr; }

    Engine &operator=(Engine &&other) noexcept {
        if (this != &other) {
            reset();
            impl_ = other.impl_;
            other.impl_ = nullptr;
        }
        return *this;
    }

    ~Engine() { reset(); }

    /* 加载模型。重复调用会先释放旧引擎。返回 false 表示失败。 */
    bool init(const char *detModelPath, const char *clsModelPath, const char *recModelPath,
              const char *keysPath, int numThreads = 4) {
        reset();
        impl_ = RapidOcrCreate(detModelPath, clsModelPath, recModelPath, keysPath, numThreads);
        return impl_ != nullptr;
    }

    explicit operator bool() const { return impl_ != nullptr; }

    /* 识别。path 为 UTF-8 编码的本地图片路径。 */
    Result detect(const std::string &imagePath, const OCR_PARAM *param = nullptr) const {
        Result result;
        if (!impl_) {
            result.code = OCR_CODE_ERR_NOT_INIT;
            result.message = "OCR engine is not initialized.";
            return result;
        }

        IRapidOcrResult *raw = param ? impl_->detect(imagePath.c_str(), param)
                                     : impl_->detect(imagePath.c_str());
        if (!raw) {
            result.code = OCR_CODE_ERR_UNKNOWN;
            result.message = "OCR returned a null result.";
            return result;
        }

        result.code = raw->code();
        const char *msg = raw->message();
        result.message = msg ? msg : "";

        int count = raw->count();
        result.items.reserve(count > 0 ? static_cast<size_t>(count) : 0u);
        for (int i = 0; i < count; ++i) {
            OCR_ITEM item{};
            if (!raw->item(i, &item)) continue;
            TextItem text;
            text.text = item.text ? item.text : "";
            text.score = item.score;
            text.boxScore = item.boxScore;
            text.angleIndex = item.angleIndex;
            for (int k = 0; k < 8; ++k) text.box[static_cast<size_t>(k)] = item.box[k];
            result.items.push_back(std::move(text));
        }

        const char *json = raw->json();
        result.json = json ? json : "";
        raw->release();
        return result;
    }

    /* 设为进程内默认引擎（C 接口 OCRBegin / SimpleOCRBegin 也会用它）。 */
    bool setDefault() const {
        if (!impl_) return false;
        impl_->setDefault();
        return true;
    }

private:
    void reset() {
        if (impl_) {
            impl_->release();
            impl_ = nullptr;
        }
    }

    IRapidOcr *impl_ = nullptr;
};

/* DLL 版本号 */
inline std::string version() {
    const char *v = OCRGetVersion();
    return v ? v : "";
}

/* 默认识别参数 */
inline OCR_PARAM defaultParam() {
    OCR_PARAM param;
    OCRParamInit(&param);
    return param;
}

}  // namespace rapidocr

#endif /* RAPIDOCR_API_HPP */
