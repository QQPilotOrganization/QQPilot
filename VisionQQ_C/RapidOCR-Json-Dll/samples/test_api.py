r"""
RapidOCR-json C DLL 调用示例 / 自测脚本（Windows x64, Python 3.8+）

用法:
    python test_api.py [图片路径]

依赖: 无（仅标准库 ctypes）。DLL 需与脚本同目录，或用环境变量指定:
    set RAPIDOCR_DLL=..\build-clib-vs2026\Release\RapidOCR-json.dll
    set RAPIDOCR_MODELS=..\..\models
"""

import ctypes as C
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
DLL_PATH = os.environ.get(
    "RAPIDOCR_DLL", os.path.join(HERE, "RapidOCR-json.dll")
)
MODELS_DIR = os.environ.get("RAPIDOCR_MODELS", os.path.join(HERE, "..", "..", "..", "models"))
print(f"models dir:",os.path.abspath(MODELS_DIR))
class OCRParam(C.Structure):
    _fields_ = [
        ("padding", C.c_int),
        ("maxSideLen", C.c_int),
        ("boxScoreThresh", C.c_float),
        ("boxThresh", C.c_float),
        ("unClipRatio", C.c_float),
        ("doAngle", C.c_int),
        ("mostAngle", C.c_int),
        ("reserved", C.c_int * 8),
    ]


class OCRItem(C.Structure):
    _fields_ = [
        ("text", C.c_char_p),
        ("score", C.c_float),
        ("boxScore", C.c_float),
        ("box", C.c_int * 8),
        ("angleIndex", C.c_int),
        ("reserved", C.c_int * 7),
    ]


def bind(dll):
    dll.OCRGetVersion.restype = C.c_char_p
    dll.OCRInit.argtypes = [C.c_char_p] * 4 + [C.c_int]
    dll.OCRInit.restype = C.c_int
    dll.OCRCreateEngine.argtypes = [C.c_char_p] * 4 + [C.c_int]
    dll.OCRCreateEngine.restype = C.c_void_p
    dll.OCRDestroyEngine.argtypes = [C.c_void_p]
    dll.OCRParamInit.argtypes = [C.POINTER(OCRParam)]
    dll.OCRBegin.argtypes = [C.c_char_p, C.POINTER(OCRParam), C.POINTER(C.c_void_p)]
    dll.OCRBegin.restype = C.c_int
    dll.SimpleOCRBegin.argtypes = [C.c_char_p, C.POINTER(C.c_void_p)]
    dll.SimpleOCRBegin.restype = C.c_int
    dll.OCRBeginEx.argtypes = [C.c_void_p, C.c_char_p, C.POINTER(OCRParam), C.POINTER(C.c_void_p)]
    dll.OCRBeginEx.restype = C.c_int
    dll.OCRStatus.argtypes = [C.c_void_p]
    dll.OCRStatus.restype = C.c_int
    dll.OCRMessage.argtypes = [C.c_void_p]
    dll.OCRMessage.restype = C.c_char_p
    dll.OCRCount.argtypes = [C.c_void_p]
    dll.OCRCount.restype = C.c_int
    dll.OCRNext.argtypes = [C.c_void_p, C.c_int]
    dll.OCRNext.restype = C.c_char_p
    dll.OCRNextItem.argtypes = [C.c_void_p, C.c_int, C.POINTER(OCRItem)]
    dll.OCRNextItem.restype = C.c_int
    dll.OCRJson.argtypes = [C.c_void_p]
    dll.OCRJson.restype = C.c_char_p
    dll.OCREnd.argtypes = [C.c_void_p]


def main():
    image = sys.argv[1] if len(sys.argv) > 1 else os.path.join(
        HERE, "test.png"
    )
    image = os.path.abspath(image)

    dll = C.CDLL(DLL_PATH)
    bind(dll)
    print("DLL:", DLL_PATH)
    print("Version:", dll.OCRGetVersion().decode("utf-8"))

    det = os.path.join(MODELS_DIR, "ch_PP-OCRv4_det_infer.onnx")
    cls = os.path.join(MODELS_DIR, "ch_ppocr_mobile_v2.0_cls_infer.onnx")
    rec = os.path.join(MODELS_DIR, "rec_ch_PP-OCRv4_infer.onnx")
    keys = os.path.join(MODELS_DIR, "dict_chinese.txt")

    if not dll.OCRInit(det.encode(), cls.encode(), rec.encode(), keys.encode(), 4):
        print("OCRInit FAILED")
        return 1
    print("OCRInit OK")

    # --- 1. 错误路径：不存在的图片 ---
    seq = C.c_void_p()
    n = dll.SimpleOCRBegin(b"Z:/no/such/image.png", C.byref(seq))
    print(f"[missing image] ret={n} status={dll.OCRStatus(seq)} msg={dll.OCRMessage(seq).decode()}")
    assert n == -1 and dll.OCRStatus(seq) == 200
    dll.OCREnd(seq)

    # --- 2. 默认参数识别 ---
    seq = C.c_void_p()
    n = dll.SimpleOCRBegin(image.encode(), C.byref(seq))
    status = dll.OCRStatus(seq)
    print(f"[simple] ret={n} status={status} count={dll.OCRCount(seq)}")
    if n > 0:
        for i in range(n):
            item = OCRItem()
            dll.OCRNextItem(seq, i, C.byref(item))
            print(f"  #{i} score={item.score:.3f} text={item.text.decode('utf-8')}")
    print("  json:", dll.OCRJson(seq).decode("utf-8")[:200], "...")
    dll.OCREnd(seq)
    assert status in (100, 101)

    # --- 3. 自定义参数 + 指定引擎 ---
    engine = dll.OCRCreateEngine(det.encode(), cls.encode(), rec.encode(), keys.encode(), 8)
    assert engine, "OCRCreateEngine failed"
    param = OCRParam()
    dll.OCRParamInit(C.byref(param))
    param.maxSideLen = 1600
    param.padding = 0
    param.doAngle = 0
    seq = C.c_void_p()
    n = dll.OCRBeginEx(engine, image.encode(), C.byref(param), C.byref(seq))
    print(f"[engine] ret={n} status={dll.OCRStatus(seq)}")
    dll.OCREnd(seq)
    dll.OCRDestroyEngine(engine)

    # --- 4. 多线程共享默认引擎（内部串行，调用方安全） ---
    import threading

    results = []
    def worker(idx):
        s = C.c_void_p()
        c = dll.SimpleOCRBegin(image.encode(), C.byref(s))
        results.append((idx, c, dll.OCRStatus(s)))
        dll.OCREnd(s)

    threads = [threading.Thread(target=worker, args=(i,)) for i in range(3)]
    [t.start() for t in threads]
    [t.join() for t in threads]
    print("[threads]", sorted(results))
    return 0


if __name__ == "__main__":
    sys.exit(main())
