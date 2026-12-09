/*
 * RapidOCR-json C++ 接口（DLL 导出，抽象接口 + 工厂）
 * ------------------------------------------------------------------
 * 与直接导出具体类（OcrLite）相比，本方案的取舍：
 *   ❌ 不导出 OcrLite 本身：它的成员含 std::string / std::vector / cv::Mat / Ort::Session，
 *      跨模块传递会绑定编译器版本、STL 实现与 CRT 堆（本 DLL 为 /MT），宿主稍有不符即崩溃。
 *   ✅ 导出纯虚接口 + C 工厂：签名里只有 int / float / const char*，
 *      内存全部在 DLL 内分配与释放，宿主只需一次虚表调用，不受 CRT / STL 影响。
 *
 * 使用方式（强烈推荐直接用同目录的 RapidOcrApi.hpp 封装类）：
 *
 *   rapidocr::IRapidOcr* engine = RapidOcrCreate(det, cls, rec, keys, 4);
 *   rapidocr::IRapidOcrResult* r = engine->detect("test.png", nullptr);
 *   for (int i = 0; i < r->count(); ++i) puts(r->text(i));
 *   r->release();
 *   engine->release();
 *
 * ABI 约定：
 *   - 仅限 MSVC 系编译器（cl / clang-cl）调用；MinGW（Itanium ABI）不兼容。
 *   - 接口只增不改：如需扩展，新增 IRapidOcr2 + RapidOcrCreate2，保持旧符号可用。
 */

#ifndef RAPIDOCR_CPP_API_H
#define RAPIDOCR_CPP_API_H

#ifndef __cplusplus
#error "RapidOcrCppApi.h 只能被 C++ 代码包含；C 调用请使用 RapidOcrApi.h"
#endif

#include "RapidOcrApi.h"

namespace rapidocr {

/* 一次识别的结果集。所有方法返回的指针生命周期到 release() 为止。 */
class IRapidOcrResult {
public:
    virtual int code() const = 0;              /* 状态码，同 OCRStatus */
    virtual const char *message() const = 0;   /* 错误描述（UTF-8） */
    virtual int count() const = 0;             /* 文本条数 */
    virtual const char *text(int index) const = 0; /* 第 index 条文本，越界返回 NULL */
    virtual int item(int index, OCR_ITEM *out) const = 0; /* 完整信息，成功返回 1 */
    virtual const char *json() const = 0;      /* 完整结果 JSON（懒加载并缓存） */

    /* 释放结果。调用后所有指针失效。 */
    virtual void release() = 0;

protected:
    virtual ~IRapidOcrResult() = default;
};

/* OCR 引擎。每个实例持有独立的 ONNX Session，可并行使用；单实例内部串行。 */
class IRapidOcr {
public:
    /* 完整参数识别。param 为 NULL 时用默认参数。 */
    virtual IRapidOcrResult *detect(const char *imagePath, const OCR_PARAM *param) = 0;

    /* 默认参数识别。 */
    virtual IRapidOcrResult *detect(const char *imagePath) = 0;

    /* 把本引擎设为进程内默认引擎（供 C 接口 OCRBegin / SimpleOCRBegin 使用）。 */
    virtual void setDefault() = 0;

    /* 释放引擎。调用后本指针失效。 */
    virtual void release() = 0;

protected:
    virtual ~IRapidOcr() = default;
};

}  // namespace rapidocr

extern "C" {
/* 创建引擎。模型路径为 4 个文件的完整路径（UTF-8）；threads <= 0 时默认 4。
 * 失败返回 NULL。返回的指针必须用 IRapidOcr::release() 释放。 */
ROC_API rapidocr::IRapidOcr *ROC_CALL RapidOcrCreate(const char *detModelPath,
                                                     const char *clsModelPath,
                                                     const char *recModelPath,
                                                     const char *keysPath,
                                                     int numThreads);
}

#endif /* RAPIDOCR_CPP_API_H */
