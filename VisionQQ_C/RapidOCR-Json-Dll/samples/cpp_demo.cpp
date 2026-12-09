// RapidOCR-json C++ 接口示例：用 rapidocr::Engine 直接识别一张图片。
//
// 构建：cmake -DOCR_OUTPUT=CLIB -DOCR_BUILD_CPP_DEMO=ON ...
// 运行：rapidocr_cpp_demo <图片路径> <模型目录>

#include <cstdio>
#include <string>

#include "RapidOcrApi.hpp"

int main(int argc, char **argv) {
#ifdef _WIN32
    system("chcp 65001 > nul");  // 控制台切 UTF-8，便于打印中文
#endif
    if (argc < 2) {
        printf("usage: %s <image> [modelsDir]\n", argv[0]);
        return 1;
    }

    std::string image = argv[1];
    std::string models = argc > 2 ? argv[2] : "models";

    rapidocr::Engine ocr((models + "/ch_PP-OCRv3_det_infer.onnx").c_str(),
                         (models + "/ch_ppocr_mobile_v2.0_cls_infer.onnx").c_str(),
                         (models + "/ch_PP-OCRv3_rec_infer.onnx").c_str(),
                         (models + "/ppocr_keys_v1.txt").c_str(), 4);
    if (!ocr) {
        printf("engine init failed\n");
        return 2;
    }

    printf("version: %s\n", rapidocr::version().c_str());

    rapidocr::Result result = ocr.detect(image);
    printf("code=%d count=%d msg=%s\n", result.code, static_cast<int>(result.items.size()),
           result.message.c_str());

    for (const auto &item : result.items) {
        printf("  [%.3f] (%d,%d)-(%d,%d) %s\n", item.score, item.box[0], item.box[1], item.box[4],
               item.box[5], item.text.c_str());
    }

    // 也可以取整份 JSON
    printf("json head: %.120s\n", result.json.c_str());
    return result.failed() ? 3 : 0;
}
