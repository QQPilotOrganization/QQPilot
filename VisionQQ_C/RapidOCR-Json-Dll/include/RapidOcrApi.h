/*
 * RapidOCR-json C 接口（DLL）
 * ------------------------------------------------------------------
 * 设计要点：
 *  1. 纯 C ABI，可被 C / C++ / C#(P/Invoke) / Python(ctypes) / Java(JNA) 调用。
 *  2. 引擎（OCR_ENGINE）与结果序列（OCR_SEQ）分离：
 *     - 引擎可常驻，内部加锁，可被多线程轮流调用；
 *     - 每次识别返回独立序列，互不干扰，用完必须 OCREnd 释放。
 *  3. 多程序/多实例：每个进程各自加载 DLL，互不影响；同一进程内如需并行识别，
 *     可用 OCRCreateEngine 创建多个引擎（每个引擎内部串行、引擎之间并行）。
 *  4. 所有返回的 const char* 均为 UTF-8，生命周期到对应 OCREnd 为止。
 *  5. 任何异常都不会跨越 DLL 边界，失败通过返回值 / OCRStatus 状态码表达。
 */

#ifndef RAPIDOCR_API_H
#define RAPIDOCR_API_H

#ifdef __cplusplus
extern "C" {
#endif

#ifdef _WIN32
#  if defined(RAPIDOCR_EXPORTS) || defined(__CLIB__)
#    define ROC_API __declspec(dllexport)
#  else
#    define ROC_API __declspec(dllimport)
#  endif
#  define ROC_CALL __cdecl
#else
#  define ROC_API
#  define ROC_CALL
#endif

/* ---------------- 类型 ---------------- */

/* OCR 引擎句柄（模型已加载，可复用于多次识别） */
typedef void *OCR_ENGINE;

/* 识别结果序列句柄（一次识别对应一个序列） */
typedef void *OCR_SEQ;

/* 识别参数。用 OCRParamInit() 取默认值；字段填 0 表示使用默认值，
 * 唯独 doAngle / mostAngle 使用 -1 表示默认值（0 = 关闭，1 = 开启）。 */
typedef struct OCR_PARAM {
    int padding;          /* 图片外围补白边宽度，默认 50 */
    int maxSideLen;       /* 图片长边缩放上限，默认 1024，0 表示不缩放 */
    float boxScoreThresh; /* 文字框置信度门限，默认 0.5 */
    float boxThresh;      /* 文字框阈值，默认 0.3 */
    float unClipRatio;    /* 文字框扩张倍率，默认 1.6 */
    int doAngle;          /* 文字方向检测：-1 默认(开)，0 关，1 开 */
    int mostAngle;        /* 角度投票：-1 默认(开)，0 关，1 开 */
    int reserved[8];      /* 预留，必须置 0 */
} OCR_PARAM;

/* 单条识别结果 */
typedef struct OCR_ITEM {
    const char *text; /* UTF-8 文本，生命周期到 OCREnd */
    float score;      /* 平均字符置信度 */
    float boxScore;   /* 文字框置信度 */
    int box[8];       /* 四点多边形，原图坐标：x0,y0,x1,y1,x2,y2,x3,y3 */
    int angleIndex;   /* 方向分类：0 正常，1 旋转 180 度 */
    int reserved[7];  /* 预留 */
} OCR_ITEM;

/* ---------------- 状态码（与 tools_flags.h 保持一致） ---------------- */

#define OCR_CODE_OK 100              /* 成功，识别到文字 */
#define OCR_CODE_OK_NONE 101         /* 成功，但图片中无文字 */
#define OCR_CODE_ERR_NOT_INIT 102    /* 引擎未初始化 */
#define OCR_CODE_ERR_ARG 103         /* 参数非法（空指针 / 序列无效等） */
#define OCR_CODE_ERR_PATH_EXIST 200  /* 图片路径不存在 */
#define OCR_CODE_ERR_PATH_CONV 201   /* 图片路径无法转换为 UTF-16 */
#define OCR_CODE_ERR_PATH_READ 202   /* 图片文件无法打开 */
#define OCR_CODE_ERR_PATH_DECODE 203 /* 图片内容无法解码 */
#define OCR_CODE_ERR_UNKNOWN 299     /* 未知错误 */
#define OCR_CODE_ERR_BASE64_DECODE 300    /* base64 解码失败 */
#define OCR_CODE_ERR_BASE64_IM_DECODE 301 /* base64 图片解码失败 */

/* ---------------- 引擎管理 ---------------- */

/* 初始化进程内默认引擎。模型路径为 4 个文件的完整路径（UTF-8）。
 * numThreads <= 0 时使用默认值 4。
 * 返回：1 成功，0 失败。重复调用会释放旧的默认引擎后重新加载。 */
ROC_API int ROC_CALL OCRInit(const char *detModelPath,
                             const char *clsModelPath,
                             const char *recModelPath,
                             const char *keysPath,
                             int numThreads);

/* 创建独立引擎（不改变默认引擎）。失败返回 NULL。
 * 用于同进程多实例并行：不同引擎之间可并发，同一引擎内部串行。 */
ROC_API OCR_ENGINE ROC_CALL OCRCreateEngine(const char *detModelPath,
                                            const char *clsModelPath,
                                            const char *recModelPath,
                                            const char *keysPath,
                                            int numThreads);

/* 销毁由 OCRCreateEngine 创建的引擎（传入默认引擎句柄无效）。 */
ROC_API void ROC_CALL OCRDestroyEngine(OCR_ENGINE engine);

/* 将某个引擎设为默认引擎（OCRBegin / SimpleOCRBegin 使用）。
 * 传入 NULL 表示清除默认引擎。返回：1 成功，0 参数无效。 */
ROC_API int ROC_CALL OCRSetDefaultEngine(OCR_ENGINE engine);

/* 取当前默认引擎句柄，未初始化时返回 NULL。 */
ROC_API OCR_ENGINE ROC_CALL OCRGetDefaultEngine(void);

/* ---------------- 识别 ---------------- */

/* 使用默认引擎识别一张图片（完整参数）。
 * 返回：识别到的文本条数（>=0）；-1 表示失败（参数非法 / 未初始化 / 读图失败）。
 * outSeq：非空时写入结果序列句柄，即使返回 -1 也可能返回一个仅承载错误码的序列，
 *         调用方必须先判断句柄非空，用完后一律 OCREnd。
 * param 可为 NULL，等价于默认参数。 */
ROC_API int ROC_CALL OCRBegin(const char *imagePath, const OCR_PARAM *param, OCR_SEQ *outSeq);

/* 使用默认引擎识别一张图片（默认参数），只需图片路径。语义同 OCRBegin。 */
ROC_API int ROC_CALL SimpleOCRBegin(const char *imagePath, OCR_SEQ *outSeq);

/* 指定引擎版本，便于多实例并发。 */
ROC_API int ROC_CALL OCRBeginEx(OCR_ENGINE engine, const char *imagePath,
                                const OCR_PARAM *param, OCR_SEQ *outSeq);
ROC_API int ROC_CALL SimpleOCRBeginEx(OCR_ENGINE engine, const char *imagePath, OCR_SEQ *outSeq);

/* ---------------- 结果读取 ---------------- */

/* 状态码：OCR_CODE_OK / OCR_CODE_OK_NONE / 2xx / 3xx。seq 为 NULL 时返回 -1。 */
ROC_API int ROC_CALL OCRStatus(OCR_SEQ seq);

/* 状态描述（错误原因）；成功时是空字符串，seq 为 NULL 时返回 "Invalid sequence." */
ROC_API const char *ROC_CALL OCRMessage(OCR_SEQ seq);

/* 结果条数，seq 为 NULL 时返回 0。 */
ROC_API int ROC_CALL OCRCount(OCR_SEQ seq);

/* 取第 index 条文本（0 基）。越界或 seq 无效返回 NULL。 */
ROC_API const char *ROC_CALL OCRNext(OCR_SEQ seq, int index);

/* 取第 index 条的完整信息（文本 / 置信度 / 包围盒）。成功返回 1，失败返回 0。
 * outItem->text 的生命周期到 OCREnd 为止。 */
ROC_API int ROC_CALL OCRNextItem(OCR_SEQ seq, int index, OCR_ITEM *outItem);

/* 取整份结果的 JSON 字符串（格式与命令行版一致：{"code":100,"data":[...]}）。
 * 首次调用时生成并缓存，生命周期到 OCREnd；seq 无效返回 NULL。 */
ROC_API const char *ROC_CALL OCRJson(OCR_SEQ seq);

/* 释放结果序列（含其文本与 JSON 缓存）。传入 NULL 安全。 */
ROC_API void ROC_CALL OCREnd(OCR_SEQ seq);

/* ---------------- 其它 ---------------- */

/* 填充默认识别参数。 */
ROC_API void ROC_CALL OCRParamInit(OCR_PARAM *param);

/* 取 DLL 版本号（UTF-8 常量字符串）。 */
ROC_API const char *ROC_CALL OCRGetVersion(void);

#ifdef __cplusplus
} /* extern "C" */
#endif

#endif /* RAPIDOCR_API_H */
