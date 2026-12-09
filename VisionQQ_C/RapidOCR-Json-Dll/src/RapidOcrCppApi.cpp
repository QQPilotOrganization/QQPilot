// RapidOCR-json C++ 接口实现：把 C 接口包装成导出类（纯虚接口 + 工厂）。
// 所有资源都在 DLL 内创建与销毁，宿主只持有虚表指针。

#ifdef __CLIB__

#include "RapidOcrCppApi.h"

#include <new>

namespace {

class ResultImpl final : public rapidocr::IRapidOcrResult {
public:
    explicit ResultImpl(OCR_SEQ seq) : seq_(seq) {}
    ~ResultImpl() override {
        if (seq_) OCREnd(seq_);
    }

    int code() const override { return OCRStatus(seq_); }

    const char *message() const override {
        const char *msg = OCRMessage(seq_);
        return msg ? msg : "";
    }

    int count() const override { return OCRCount(seq_); }

    const char *text(int index) const override { return OCRNext(seq_, index); }

    int item(int index, OCR_ITEM *out) const override { return OCRNextItem(seq_, index, out); }

    const char *json() const override {
        const char *j = OCRJson(seq_);
        return j ? j : "";
    }

    void release() override { delete this; }

private:
    OCR_SEQ seq_ = nullptr;
};

class EngineImpl final : public rapidocr::IRapidOcr {
public:
    explicit EngineImpl(OCR_ENGINE engine) : engine_(engine) {}
    ~EngineImpl() override {
        if (engine_) OCRDestroyEngine(engine_);
    }

    rapidocr::IRapidOcrResult *detect(const char *imagePath, const OCR_PARAM *param) override {
        OCR_SEQ seq = nullptr;
        OCRBeginEx(engine_, imagePath, param, &seq);
        if (!seq) return nullptr;
        return new (std::nothrow) ResultImpl(seq);
    }

    rapidocr::IRapidOcrResult *detect(const char *imagePath) override {
        OCR_SEQ seq = nullptr;
        SimpleOCRBeginEx(engine_, imagePath, &seq);
        if (!seq) return nullptr;
        return new (std::nothrow) ResultImpl(seq);
    }

    void setDefault() override { OCRSetDefaultEngine(engine_); }

    void release() override { delete this; }

private:
    OCR_ENGINE engine_ = nullptr;
};

}  // namespace

extern "C" ROC_API rapidocr::IRapidOcr *ROC_CALL RapidOcrCreate(const char *detModelPath,
                                                                const char *clsModelPath,
                                                                const char *recModelPath,
                                                                const char *keysPath,
                                                                int numThreads) {
    try {
        OCR_ENGINE engine =
            OCRCreateEngine(detModelPath, clsModelPath, recModelPath, keysPath, numThreads);
        if (!engine) return nullptr;

        rapidocr::IRapidOcr *obj = new (std::nothrow) EngineImpl(engine);
        if (!obj) {
            OCRDestroyEngine(engine);
            return nullptr;
        }
        return obj;
    } catch (...) {
        return nullptr;
    }
}

#endif  // __CLIB__
