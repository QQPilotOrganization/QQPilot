// RapidOCR-json C 接口实现（DLL）
// 仅在使用 __CLIB__ 构建时参与编译。

#ifdef __CLIB__

#include "RapidOcrApi.h"

#include <windows.h>

#include <cstdio>
#include <cstring>
#include <memory>
#include <mutex>
#include <string>
#include <vector>

#include "OcrLite.h"
#include "OcrStruct.h"
#include "nlohmann_json.hpp"
#include "tools_flags.h"
#include "version.h"

// 状态码与内部定义必须一致，避免两套常量漂移。
static_assert(OCR_CODE_OK == CODE_OK, "status code mismatch");
static_assert(OCR_CODE_OK_NONE == CODE_OK_NONE, "status code mismatch");
static_assert(OCR_CODE_ERR_PATH_EXIST == CODE_ERR_PATH_EXIST, "status code mismatch");
static_assert(OCR_CODE_ERR_PATH_CONV == CODE_ERR_PATH_CONV, "status code mismatch");
static_assert(OCR_CODE_ERR_PATH_READ == CODE_ERR_PATH_READ, "status code mismatch");
static_assert(OCR_CODE_ERR_PATH_DECODE == CODE_ERR_PATH_DECODE, "status code mismatch");
static_assert(OCR_CODE_ERR_UNKNOWN == CODE_ERR_UNKNOW, "status code mismatch");

namespace {

const int kDefaultPadding = 50;
const int kDefaultMaxSideLen = 1024;
const float kDefaultBoxScoreThresh = 0.5f;
const float kDefaultBoxThresh = 0.3f;
const float kDefaultUnClipRatio = 1.6f;

struct OcrEngine {
    OcrLite lite;
    std::mutex mutex;  // 同一引擎内部串行；不同引擎可并行
    int numThreads = 4;
};

struct OcrItem {
    std::string text;
    float score = 0.0f;
    float boxScore = 0.0f;
    int box[8] = {0};
    int angleIndex = 0;
};

struct OcrSeq {
    std::vector<OcrItem> items;
    int status = OCR_CODE_OK;
    std::string message;
    std::string json;
    bool jsonBuilt = false;
    std::mutex jsonMutex;
};

// 默认引擎（由 OCRInit 创建并持有）
std::mutex g_defaultMutex;
std::unique_ptr<OcrEngine> g_initEngine;
OcrEngine *g_defaultEngine = nullptr;  // 可指向 g_initEngine 或用户自建引擎

// 已创建的引擎集合，用于校验 OCRDestroyEngine 句柄
std::mutex g_engineSetMutex;
std::vector<OcrEngine *> g_engines;

bool utf8ToWide(const char *utf8, std::wstring &out) {
    if (!utf8 || !*utf8) return false;
    int len = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, utf8, -1, nullptr, 0);
    if (len <= 1) return false;
    out.resize(static_cast<size_t>(len - 1));
    int written = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, utf8, -1, &out[0], len);
    if (written <= 0) return false;
    out.resize(static_cast<size_t>(written - 1));
    return true;
}

// 读图：把错误码/信息写进 status/message，失败返回空 Mat。
cv::Mat imreadPath(const char *imagePath, int &status, std::string &message) {
    std::wstring wpath;
    if (!utf8ToWide(imagePath, wpath)) {
        status = OCR_CODE_ERR_PATH_CONV;
        message = std::string("Image path failed to convert to utf-16. Path: \"") +
                  (imagePath ? imagePath : "(null)") + "\"";
        return cv::Mat();
    }

    DWORD attr = GetFileAttributesW(wpath.c_str());
    if (attr == INVALID_FILE_ATTRIBUTES || (attr & FILE_ATTRIBUTE_DIRECTORY)) {
        status = OCR_CODE_ERR_PATH_EXIST;
        message = std::string("Image path does not exist. Path: \"") + imagePath + "\"";
        return cv::Mat();
    }

    FILE *fp = _wfopen(wpath.c_str(), L"rb");
    if (!fp) {
        status = OCR_CODE_ERR_PATH_READ;
        message = std::string("Image open failed. Path: \"") + imagePath + "\"";
        return cv::Mat();
    }

    cv::Mat img;
    if (fseek(fp, 0, SEEK_END) == 0) {
        long size = ftell(fp);
        if (size > 0) {
            std::vector<unsigned char> buffer(static_cast<size_t>(size));
            fseek(fp, 0, SEEK_SET);
            size_t readBytes = fread(buffer.data(), 1, buffer.size(), fp);
            if (readBytes == buffer.size()) {
                img = cv::imdecode(buffer, cv::IMREAD_COLOR);
            }
        }
    }
    fclose(fp);

    if (img.empty()) {
        status = OCR_CODE_ERR_PATH_DECODE;
        message = std::string("Image decode failed. Path: \"") + imagePath + "\"";
    }
    return img;
}

void resolveParam(const OCR_PARAM *src, int &padding, int &maxSideLen, float &boxScoreThresh,
                  float &boxThresh, float &unClipRatio, bool &doAngle, bool &mostAngle) {
    padding = kDefaultPadding;
    maxSideLen = kDefaultMaxSideLen;
    boxScoreThresh = kDefaultBoxScoreThresh;
    boxThresh = kDefaultBoxThresh;
    unClipRatio = kDefaultUnClipRatio;
    doAngle = true;
    mostAngle = true;

    if (!src) return;

    if (src->padding > 0) padding = src->padding;
    if (src->maxSideLen > 0) maxSideLen = src->maxSideLen;
    if (src->boxScoreThresh > 0.0f) boxScoreThresh = src->boxScoreThresh;
    if (src->boxThresh > 0.0f) boxThresh = src->boxThresh;
    if (src->unClipRatio > 0.0f) unClipRatio = src->unClipRatio;
    if (src->doAngle >= 0) doAngle = src->doAngle != 0;
    if (src->mostAngle >= 0) mostAngle = src->mostAngle != 0;
}

OcrEngine *resolveEngine(OCR_ENGINE engine) {
    if (engine) return static_cast<OcrEngine *>(engine);
    std::lock_guard<std::mutex> lock(g_defaultMutex);
    return g_defaultEngine;
}

// 核心识别流程。engine 可为 NULL（未初始化）。
int detectToSeq(OcrEngine *engine, const char *imagePath, const OCR_PARAM *param, OCR_SEQ *outSeq) {
    if (outSeq) *outSeq = nullptr;

    if (!imagePath) {
        if (outSeq) {
            OcrSeq *seq = new OcrSeq();
            seq->status = OCR_CODE_ERR_ARG;
            seq->message = "imagePath is null.";
            *outSeq = seq;
        }
        return -1;
    }

    if (!engine) {
        if (outSeq) {
            OcrSeq *seq = new OcrSeq();
            seq->status = OCR_CODE_ERR_NOT_INIT;
            seq->message = "OCR engine is not initialized. Call OCRInit first.";
            *outSeq = seq;
        }
        return -1;
    }

    // 用 unique_ptr 托管，异常路径下也不会泄漏序列
    std::unique_ptr<OcrSeq> holder(new OcrSeq());
    OcrSeq *seq = holder.get();

    int padding, maxSideLen;
    float boxScoreThresh, boxThresh, unClipRatio;
    bool doAngle, mostAngle;
    resolveParam(param, padding, maxSideLen, boxScoreThresh, boxThresh, unClipRatio, doAngle,
                 mostAngle);

    int readStatus = OCR_CODE_OK;
    std::string readMessage;
    cv::Mat img = imreadPath(imagePath, readStatus, readMessage);
    if (img.empty()) {
        seq->status = readStatus;
        seq->message = readMessage;
        if (outSeq) *outSeq = holder.release();
        return -1;
    }

    try {
        OcrResult result;
        {
            // 同一引擎内部串行，避免共享会话状态竞争
            std::lock_guard<std::mutex> lock(engine->mutex);
            result = engine->lite.detect(img, padding, maxSideLen, boxScoreThresh, boxThresh,
                                         unClipRatio, doAngle, mostAngle);
        }

        for (const auto &block : result.textBlocks) {
            if (block.text.empty()) continue;
            OcrItem item;
            item.text = block.text;
            item.boxScore = block.boxScore;
            item.angleIndex = block.angleIndex;

            float scoreSum = 0.0f;
            for (float s : block.charScores) scoreSum += s;
            item.score = block.charScores.empty()
                             ? block.boxScore
                             : scoreSum / static_cast<float>(block.charScores.size());

            if (block.boxPoint.size() >= 4) {
                for (int i = 0; i < 4; ++i) {
                    item.box[i * 2] = block.boxPoint[i].x;
                    item.box[i * 2 + 1] = block.boxPoint[i].y;
                }
            }
            seq->items.emplace_back(std::move(item));
        }

        seq->status = seq->items.empty() ? OCR_CODE_OK_NONE : OCR_CODE_OK;
        if (seq->items.empty()) seq->message = MSG_OK_NONE;
    } catch (const std::exception &e) {
        seq->items.clear();
        seq->status = OCR_CODE_ERR_UNKNOWN;
        seq->message = std::string("OCR failed: ") + e.what();
    } catch (...) {
        seq->items.clear();
        seq->status = OCR_CODE_ERR_UNKNOWN;
        seq->message = "OCR failed: unknown exception.";
    }

    int count = static_cast<int>(seq->items.size());
    if (outSeq) *outSeq = holder.release();
    return seq->status == OCR_CODE_ERR_UNKNOWN ? -1 : count;
}

OcrEngine *createEngine(const char *det, const char *cls, const char *rec, const char *keys,
                        int numThreads, std::string *error) {
    if (!det || !cls || !rec || !keys) {
        if (error) *error = "model path is null.";
        return nullptr;
    }

    std::unique_ptr<OcrEngine> engine(new OcrEngine());
    engine->numThreads = numThreads > 0 ? numThreads : 4;
    try {
        engine->lite.initLogger(false, false, false);
        engine->lite.setNumThread(engine->numThreads);
        engine->lite.setGpuIndex(-1);
        if (!engine->lite.initModels(det, cls, rec, keys)) {
            if (error) *error = "initModels returned false.";
            return nullptr;
        }
    } catch (const std::exception &e) {
        if (error) *error = std::string("initModels failed: ") + e.what();
        return nullptr;
    } catch (...) {
        if (error) *error = "initModels failed: unknown exception.";
        return nullptr;
    }

    OcrEngine *raw = engine.release();
    {
        std::lock_guard<std::mutex> lock(g_engineSetMutex);
        g_engines.push_back(raw);
    }
    return raw;
}

}  // namespace

extern "C" {

ROC_API int ROC_CALL OCRInit(const char *detModelPath, const char *clsModelPath,
                             const char *recModelPath, const char *keysPath, int numThreads) {
    try {
        std::string error;
        OcrEngine *engine =
            createEngine(detModelPath, clsModelPath, recModelPath, keysPath, numThreads, &error);
        if (!engine) return 0;

        std::lock_guard<std::mutex> lock(g_defaultMutex);
        // g_initEngine 析构会释放旧引擎；用户自建的引擎不受影响。
        g_initEngine.reset(engine);
        g_defaultEngine = engine;
        return 1;
    } catch (...) {
        return 0;
    }
}

ROC_API OCR_ENGINE ROC_CALL OCRCreateEngine(const char *detModelPath, const char *clsModelPath,
                                            const char *recModelPath, const char *keysPath,
                                            int numThreads) {
    try {
        return createEngine(detModelPath, clsModelPath, recModelPath, keysPath, numThreads, nullptr);
    } catch (...) {
        return nullptr;
    }
}

ROC_API void ROC_CALL OCRDestroyEngine(OCR_ENGINE engine) {
    if (!engine) return;
    OcrEngine *target = static_cast<OcrEngine *>(engine);
    bool found = false;
    {
        std::lock_guard<std::mutex> lock(g_engineSetMutex);
        for (auto it = g_engines.begin(); it != g_engines.end(); ++it) {
            if (*it == target) {
                g_engines.erase(it);
                found = true;
                break;
            }
        }
    }
    if (!found) return;  // 非本 DLL 创建的句柄，忽略

    {
        std::lock_guard<std::mutex> lock(g_defaultMutex);
        if (g_defaultEngine == target) g_defaultEngine = nullptr;
        if (g_initEngine.get() == target) {
            g_initEngine.release();  // 交给下面的 delete，避免二次释放
        }
    }
    delete target;
}

ROC_API int ROC_CALL OCRSetDefaultEngine(OCR_ENGINE engine) {
    if (engine) {
        OcrEngine *target = static_cast<OcrEngine *>(engine);
        std::lock_guard<std::mutex> lock(g_engineSetMutex);
        bool found = false;
        for (OcrEngine *item : g_engines) {
            if (item == target) {
                found = true;
                break;
            }
        }
        if (!found) return 0;
    }
    std::lock_guard<std::mutex> lock(g_defaultMutex);
    g_defaultEngine = static_cast<OcrEngine *>(engine);
    return 1;
}

ROC_API OCR_ENGINE ROC_CALL OCRGetDefaultEngine(void) {
    std::lock_guard<std::mutex> lock(g_defaultMutex);
    return g_defaultEngine;
}

ROC_API int ROC_CALL OCRBegin(const char *imagePath, const OCR_PARAM *param, OCR_SEQ *outSeq) {
    try {
        return detectToSeq(resolveEngine(nullptr), imagePath, param, outSeq);
    } catch (...) {
        if (outSeq) *outSeq = nullptr;
        return -1;
    }
}

ROC_API int ROC_CALL SimpleOCRBegin(const char *imagePath, OCR_SEQ *outSeq) {
    try {
        return detectToSeq(resolveEngine(nullptr), imagePath, nullptr, outSeq);
    } catch (...) {
        if (outSeq) *outSeq = nullptr;
        return -1;
    }
}

ROC_API int ROC_CALL OCRBeginEx(OCR_ENGINE engine, const char *imagePath, const OCR_PARAM *param,
                                OCR_SEQ *outSeq) {
    try {
        return detectToSeq(static_cast<OcrEngine *>(engine), imagePath, param, outSeq);
    } catch (...) {
        if (outSeq) *outSeq = nullptr;
        return -1;
    }
}

ROC_API int ROC_CALL SimpleOCRBeginEx(OCR_ENGINE engine, const char *imagePath, OCR_SEQ *outSeq) {
    try {
        return detectToSeq(static_cast<OcrEngine *>(engine), imagePath, nullptr, outSeq);
    } catch (...) {
        if (outSeq) *outSeq = nullptr;
        return -1;
    }
}

ROC_API int ROC_CALL OCRStatus(OCR_SEQ seq) {
    if (!seq) return -1;
    return static_cast<OcrSeq *>(seq)->status;
}

ROC_API const char *ROC_CALL OCRMessage(OCR_SEQ seq) {
    if (!seq) return "Invalid sequence.";
    return static_cast<OcrSeq *>(seq)->message.c_str();
}

ROC_API int ROC_CALL OCRCount(OCR_SEQ seq) {
    if (!seq) return 0;
    return static_cast<int>(static_cast<OcrSeq *>(seq)->items.size());
}

ROC_API const char *ROC_CALL OCRNext(OCR_SEQ seq, int index) {
    if (!seq) return nullptr;
    OcrSeq *s = static_cast<OcrSeq *>(seq);
    if (index < 0 || index >= static_cast<int>(s->items.size())) return nullptr;
    return s->items[static_cast<size_t>(index)].text.c_str();
}

ROC_API int ROC_CALL OCRNextItem(OCR_SEQ seq, int index, OCR_ITEM *outItem) {
    if (!seq || !outItem) return 0;
    OcrSeq *s = static_cast<OcrSeq *>(seq);
    if (index < 0 || index >= static_cast<int>(s->items.size())) return 0;
    const OcrItem &src = s->items[static_cast<size_t>(index)];
    memset(outItem, 0, sizeof(OCR_ITEM));
    outItem->text = src.text.c_str();
    outItem->score = src.score;
    outItem->boxScore = src.boxScore;
    for (int i = 0; i < 8; ++i) outItem->box[i] = src.box[i];
    outItem->angleIndex = src.angleIndex;
    return 1;
}

ROC_API const char *ROC_CALL OCRJson(OCR_SEQ seq) {
    if (!seq) return nullptr;
    OcrSeq *s = static_cast<OcrSeq *>(seq);
    std::lock_guard<std::mutex> lock(s->jsonMutex);
    if (s->jsonBuilt) return s->json.c_str();

    nlohmann::json out;
    out["code"] = s->status;
    if (s->status == OCR_CODE_OK) {
        out["data"] = nlohmann::json::array();
        for (const auto &item : s->items) {
            nlohmann::json j;
            j["text"] = item.text;
            j["score"] = item.score;
            j["box"] = {{item.box[0], item.box[1]},
                        {item.box[2], item.box[3]},
                        {item.box[4], item.box[5]},
                        {item.box[6], item.box[7]}};
            out["data"].push_back(j);
        }
    } else {
        out["data"] = s->message;
    }
    try {
        s->json = out.dump(-1, ' ', false);
    } catch (...) {
        s->json = "{\"code\":299,\"data\":\"JSON dump failed.\"}";
    }
    s->jsonBuilt = true;
    return s->json.c_str();
}

ROC_API void ROC_CALL OCREnd(OCR_SEQ seq) {
    if (!seq) return;
    delete static_cast<OcrSeq *>(seq);
}

ROC_API void ROC_CALL OCRParamInit(OCR_PARAM *param) {
    if (!param) return;
    memset(param, 0, sizeof(OCR_PARAM));
    param->padding = kDefaultPadding;
    param->maxSideLen = kDefaultMaxSideLen;
    param->boxScoreThresh = kDefaultBoxScoreThresh;
    param->boxThresh = kDefaultBoxThresh;
    param->unClipRatio = kDefaultUnClipRatio;
    param->doAngle = 1;
    param->mostAngle = 1;
}

ROC_API const char *ROC_CALL OCRGetVersion(void) {
    static const std::string version = std::string("RapidOCR-json ") + VERSION;
    return version.c_str();
}

}  // extern "C"

#endif  // __CLIB__
