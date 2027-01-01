
#include "pch.h"
#include "dhash.h"
#include "stbImage.h"
#include "../common/stb_image_resize2.h"
#include <cstring>

namespace {
#ifndef DHASH_IMPLMENTATION
}
#endif


#ifdef DHASH_IMPLMENTATION
constexpr int kMaxHashSize = 16;

bool nearColor(unsigned char r, unsigned char g, unsigned char b, int tr, int tg, int tb, int tolerance)
{
    return std::abs(static_cast<int>(r) - tr) <= tolerance
        && std::abs(static_cast<int>(g) - tg) <= tolerance
        && std::abs(static_cast<int>(b) - tb) <= tolerance;
}

/// 与 Pillow 的 RGB -> L 一致（四舍五入）。
unsigned char toGray(const unsigned char* rgb)
{
    return static_cast<unsigned char>(
        (rgb[0] * 19595 + rgb[1] * 38470 + rgb[2] * 7471 + 32768) >> 16);
}

/// 对已加载的 RGB 图里 (x,y,w,h) 这一块算 dHash。
bool dhashCrop(
    const unsigned char* image,
    int imageWidth,
    int imageHeight,
    int x,
    int y,
    int w,
    int h,
    int hashSize,
    unsigned long long out[4])
{
    for (int i = 0; i < 4; ++i) {
        out[i] = 0;
    }
    if (image == nullptr || hashSize < 1 || hashSize > kMaxHashSize) {
        return false;
    }
    if (x < 0 || y < 0 || w <= 0 || h <= 0 || x > imageWidth - w || y > imageHeight - h) {
        return false;
    }

    std::vector<unsigned char> crop(static_cast<size_t>(w) * h * 3);
    for (int row = 0; row < h; ++row) {
        std::memcpy(
            crop.data() + static_cast<size_t>(row) * w * 3,
            image + (static_cast<size_t>(y + row) * imageWidth + x) * 3,
            static_cast<size_t>(w) * 3);
    }

    const int resizedWidth = hashSize + 1;
    std::vector<unsigned char> resized(static_cast<size_t>(resizedWidth) * hashSize * 3);
    STBIR_RESIZE state;
    stbir_resize_init(
        &state,
        crop.data(),
        w,
        h,
        0,
        resized.data(),
        resizedWidth,
        hashSize,
        0,
        STBIR_RGB,
        STBIR_TYPE_UINT8);
    // Pillow 的 resize 默认用 BICUBIC（Catmull-Rom）；指定同一族滤波器，
    // 测过的样例里 dHash 与 Python 逐位一致。
    stbir_set_filters(&state, STBIR_FILTER_CATMULLROM, STBIR_FILTER_CATMULLROM);
    if (!stbir_resize_extended(&state)) {
        return false;
    }

    unsigned char bytes[32] = {};
    for (int row = 0; row < hashSize; ++row) {
        for (int col = 0; col < hashSize; ++col) {
            const unsigned char* left =
                &resized[(static_cast<size_t>(row) * resizedWidth + col) * 3];
            const unsigned char* right = left + 3;
            if (toGray(left) > toGray(right)) {
                const int bit = row * hashSize + col;
                bytes[bit >> 3] |= static_cast<unsigned char>(1u << (bit & 7));
            }
        }
    }

    // Python 每凑满 8 位输出一个十六进制字节；hashSize 不是 8 的倍数时，
    // 最后那个不完整的字节同样被丢弃，这里保持一致。
    const int byteCount = hashSize * hashSize / 8;
    for (int word = 0; word < 4; ++word) {
        unsigned long long value = 0;
        for (int i = 0; i < 8; ++i) {
            const int index = word * 8 + i;
            value = (value << 8)
                | (index < byteCount ? static_cast<unsigned long long>(bytes[index]) : 0);
        }
        out[word] = value;
    }
    return true;
}

bool loadRgb(const char* imagePath, StbiImage& image, int& width, int& height)
{
    int channels = 0;
    width = 0;
    height = 0;
    image = stbiLoad(imagePath, &width, &height, &channels, 3);
    return static_cast<bool>(image) && width > 0 && height > 0;
}

int dhashPath(
    const char* imagePath,
    bool hasRegion,
    int x,
    int y,
    int w,
    int h,
    int hashSize,
    DhashValue* outHash)
{
    if (outHash == nullptr) {
        return -4;
    }
    for (int i = 0; i < 4; ++i) {
        outHash->parts[i] = 0;
    }
    if (imagePath == nullptr || hashSize < 1 || hashSize > kMaxHashSize) {
        return -4;
    }
    if (hasRegion && (x < 0 || y < 0 || w <= 0 || h <= 0)) {
        return -4;
    }

    StbiImage image;
    int imageWidth = 0;
    int imageHeight = 0;
    if (!loadRgb(imagePath, image, imageWidth, imageHeight)) {
        return -2;
    }

    int rx = 0;
    int ry = 0;
    int rw = imageWidth;
    int rh = imageHeight;
    if (hasRegion) {
        if (x > imageWidth - w || y > imageHeight - h) {
            return -4;
        }
        rx = x;
        ry = y;
        rw = w;
        rh = h;
    }
    if (!dhashCrop(image.get(), imageWidth, imageHeight, rx, ry, rw, rh, hashSize, outHash->parts)) {
        return -4;
    }
    return 1;
}

std::vector<DhashWord> g_words;

} // namespace

extern "C" DHASH_API int GetAllWordStart(
    const char* imagePath,
    int eqTolerance,
    int erodeFactor,
    int hashSize)
{
    g_words.clear();
    if (imagePath == nullptr || eqTolerance < 0 || erodeFactor < 0
        || hashSize < 1 || hashSize > kMaxHashSize) {
        return -4;
    }

    StbiImage image;
    int width = 0;
    int height = 0;
    if (!loadRgb(imagePath, image, width, height)) {
        return -2;
    }

    const size_t pixelCount = static_cast<size_t>(width) * height;
    std::vector<unsigned char> mask(pixelCount, 0);
    for (int y = 0; y < height; ++y) {
        const unsigned char* row = image.get() + static_cast<size_t>(y) * width * 3;
        for (int x = 0; x < width; ++x) {
            const unsigned char* pixel = row + static_cast<size_t>(x) * 3;
            if (nearColor(pixel[0], pixel[1], pixel[2], 5, 5, 5, eqTolerance)
                || nearColor(pixel[0], pixel[1], pixel[2], 255, 66, 34, eqTolerance)) {
                mask[static_cast<size_t>(y) * width + x] = 255;
            }
        }
    }

    // Python 的 erode() 实际做的是膨胀：只把内部区域的命中点作为种子，
    // 向四周各扩 factor 像素（范围 [v-factor, v+factor)）。
    std::vector<unsigned char> hits(pixelCount, 0);
    if (erodeFactor > 0) {
        const size_t span = static_cast<size_t>(erodeFactor) * 2;
        for (int y = erodeFactor; y < height - erodeFactor; ++y) {
            for (int x = erodeFactor; x < width - erodeFactor; ++x) {
                if (!mask[static_cast<size_t>(y) * width + x]) {
                    continue;
                }
                for (int yy = y - erodeFactor; yy < y + erodeFactor; ++yy) {
                    std::memset(
                        hits.data() + static_cast<size_t>(yy) * width + (x - erodeFactor),
                        255,
                        span);
                }
            }
        }
    }

    std::vector<unsigned char> visited(pixelCount, 0);
    std::vector<int> stack;
    stack.reserve(256);
    for (;;) {
        int seed = -1;
        for (size_t i = 0; i < pixelCount; ++i) {
            if (hits[i] != 0) {
                seed = static_cast<int>(i);
                break;
            }
        }
        if (seed < 0) {
            break;
        }

        std::fill(visited.begin(), visited.end(), 0);
        stack.clear();
        stack.push_back(seed);
        int minX = width;
        int minY = height;
        int maxX = -1;
        int maxY = -1;
        while (!stack.empty()) {
            const int index = stack.back();
            stack.pop_back();
            if (visited[static_cast<size_t>(index)] || !hits[static_cast<size_t>(index)]) {
                continue;
            }
            visited[static_cast<size_t>(index)] = 1;
            const int x = index % width;
            const int y = index / width;
            if (x < minX) minX = x;
            if (x > maxX) maxX = x;
            if (y < minY) minY = y;
            if (y > maxY) maxY = y;
            if (x > 0) stack.push_back(index - 1);
            if (x + 1 < width) stack.push_back(index + 1);
            if (y > 0) stack.push_back(index - width);
            if (y + 1 < height) stack.push_back(index + width);
        }

        // 与 Python 一致：bbox 用 max-min 作为宽高，crop 的右下边界是开区间。
        const int boxWidth = maxX - minX;
        const int boxHeight = maxY - minY;
        DhashWord word = {};
        if (!dhashCrop(
                image.get(),
                width,
                height,
                minX,
                minY,
                boxWidth,
                boxHeight,
                hashSize,
                word.hash)) {
            g_words.clear();
            return -4;
        }
        word.x = static_cast<unsigned>(minX);
        word.y = static_cast<unsigned>(minY);
        word.w = static_cast<unsigned>(boxWidth);
        word.h = static_cast<unsigned>(boxHeight);
        g_words.push_back(word);

        // Python 找到一块后会把 bbox 向右下各多清一格再找下一块，这里照做。
        for (int yy = minY; yy < maxY + 2; ++yy) {
            std::memset(
                hits.data() + static_cast<size_t>(yy) * width + minX,
                0,
                static_cast<size_t>(boxWidth) + 2);
        }
    }
    return static_cast<int>(g_words.size());
}

extern "C" DHASH_API DhashWord GetAllWordNext(int index)
{
    if (index < 0 || static_cast<size_t>(index) >= g_words.size()) {
        return DhashWord{};
    }
    return g_words[static_cast<size_t>(index)];
}

extern "C" DHASH_API void GetAllWordEnd()
{
    std::vector<DhashWord>().swap(g_words);
}

extern "C" DHASH_API int DhashImage(const char* imagePath, int hashSize, DhashValue* outHash)
{
    return dhashPath(imagePath, false, 0, 0, 0, 0, hashSize, outHash);
}

extern "C" DHASH_API int DhashRegion(
    const char* imagePath,
    int x,
    int y,
    int w,
    int h,
    int hashSize,
    DhashValue* outHash)
{
    return dhashPath(imagePath, true, x, y, w, h, hashSize, outHash);
}

#endif