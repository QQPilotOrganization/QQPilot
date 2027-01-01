#pragma once

#ifdef DHASH_IMPLMENTATION

// 从聊天列表截图里切出文字块并算 dHash，
// 以及给窗口截图的任意区域（例如聊天名称）算 dHash。
// 缺陷不在这里，是Websocket API目前不可用的原因是逻辑缺陷
#if defined(_WIN32)
#define DHASH_API __declspec(dllexport)
#else
#define DHASH_API __attribute__((visibility("default")))
#endif

#ifdef __cplusplus
extern "C" {
#endif

/// dHash 结果。
///
/// hashSize=16 时是 16x16=256 位，放不进一个整数；这里用 4 个 u64 保存，
/// 顺序和把 Python 返回的十六进制串当作大端整数一致：parts[0] 是最高 64 位。
/// hashSize=8 时只有 parts[0] 有内容，可以直接当一个 u64 用。
typedef struct DhashValue
{
    unsigned long long parts[4];
} DhashValue;

/// 聊天列表里切出来的一块文字：在原图里的位置，以及这块区域的 dHash。
typedef struct DhashWord
{
    unsigned x;
    unsigned y;
    unsigned w;
    unsigned h;
    unsigned long long hash[4];
} DhashWord;

/// 按 colorSelector.py 的流程处理 imagePath：
/// 取指定颜色的像素 -> 按 erodeFactor 膨胀 -> 找四连通区域 -> 每个 bbox 算 dHash。
///
/// hashSize 是 dHash 的网格边长（Python 里的 hash_size，16 即 256 位）。
/// 返回文字块数量；失败返回 -2（图片加载失败）或 -4（参数非法）。
/// 结果用 GetAllWordNext 取，用完调 GetAllWordEnd。
DHASH_API int GetAllWordStart(const char* imagePath, int eqTolerance, int erodeFactor, int hashSize);

/// 取第 index 个文字块（越界时返回全 0）。
DHASH_API DhashWord GetAllWordNext(int index);

/// 释放 GetAllWordStart 的结果。
DHASH_API void GetAllWordEnd();

/// 对整张图片算 dHash。成功返回 1，-2 图片加载失败，-4 参数非法。
DHASH_API int DhashImage(const char* imagePath, int hashSize, DhashValue* outHash);

/// 对图片里的 (x,y,w,h) 区域算 dHash（等价于 Python 先 crop 再算）。
/// 返回值同 DhashImage。
DHASH_API int DhashRegion(const char* imagePath, int x, int y, int w, int h, int hashSize, DhashValue* outHash);

#ifdef __cplusplus
}
#endif
#endif