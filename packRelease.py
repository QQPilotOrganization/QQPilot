#!/usr/bin/env python3
"""收集 QQPilot 的发布文件，生成 x64 / ARM64 发布目录并打包成 .7z。

版本更新时只需要改下面 TARGETS 里的两个目标文件夹。
脚本只收集已经编译/生成好的文件，不会自动编译 C++ 或 Rust 项目。
"""

from __future__ import annotations

import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent

for _stream in (sys.stdout, sys.stderr):
    if hasattr(_stream, "reconfigure"):
        _stream.reconfigure(encoding="utf-8", errors="replace", line_buffering=True)

# ================= 版本更新时只改这里 =================
TARGETS = {
    "x64": "releaseBuild/1.5.21 x64",
    "ARM64": "releaseBuild/1.5.21 ARM64",
}
# ======================================================

SEVEN_ZIP = "7z.exe"

QQPILOT = ROOT / "qqpilot5"
OPTION3 = ROOT / "option3"
VISION = ROOT / "VisionQQ_C"
RELEASE_ROOT = ROOT / "releaseBuild"

# 目标目录架构 -> (Rust target triple, C++ 输出目录名)
ARCH = {
    "x64": ("x86_64-pc-windows-msvc", "x64"),
    "ARM64": ("aarch64-pc-windows-msvc", "ARM64"),
}

# 发布包里的路径 -> VisionQQ_C/<架构>/Release 里的文件名
CPP_FILES = {
    "菜单.exe": "MFCLauncher.exe",
    "data/audio.dll": "Audio.dll",
    "data/Clocalization.dll": "Clocalization.dll",
    "data/Focus2.dll": "Focus2.dll",
    "data/ImageImport.exe": "ImageImport.exe",
    "data/InfoRunning2.exe": "InfoRunning2.exe",
    "data/InputEvent.dll": "InputEvent.dll",
    "data/ScaleToINI.exe": "ScaleToINI.exe",
    "data/ScreenCapture.dll": "ScreenCapture.dll",
    "data/uploadFile.dll": "uploadFile.dll",
    "data/UploadFiles.exe": "UploadFiles.exe",
    "data/uploadImage2.exe": "uploadImage2.exe",
    "data/Vision.dll": "Vision.dll",
}

# x64 的 InputEvent / uploadFile 没有出现在 VisionQQ_C/x64/Release 里，
# 这两个沿用 qqpilot5 目录下的 x64 版本。
CPP_FALLBACKS = {
    "InputEvent.dll": QQPILOT / "InputEvent.dll",
    "uploadFile.dll": QQPILOT / "uploadFile.dll",
}

# 发布包 data/ 里的资源文件（相对仓库根目录）
DATA_FILES = {
    "copy.png": "qqpilot5/copy.png",
    "datasetTiny.json": "qqpilot5/datasetTiny.json",
    "file.png": "qqpilot5/file.png",
    "record.png": "qqpilot5/record.png",
    "recording.png": "qqpilot5/recording.png",
    "system.txt": "system.txt",
    "tokencount.txt": "qqpilot5/tokencount.txt",
    "uploadImage.png": "qqpilot5/uploadImage.png",
    "zh-CN.json": "qqpilot5/zh-CN.json",
}


def version_from_target(target: Path) -> str:
    """1.5.22 x64 -> 1.5.22；写入 data/config.ini 的 version。"""
    name = target.name
    for suffix in (" x64", " ARM64"):
        if name.lower().endswith(suffix.lower()):
            return name[: -len(suffix)]
    return name


def build_plan(arch: str) -> list[tuple[Path, Path]]:
    """返回 [(源文件, 发布目录内的相对路径), ...]。"""
    triple, cpp_arch = ARCH[arch]
    cpp_dir = VISION / cpp_arch / "Release"
    plan: list[tuple[Path, Path]] = []

    for dest_name, source_name in CPP_FILES.items():
        source = cpp_dir / source_name
        if not source.is_file() and source_name in CPP_FALLBACKS:
            source = CPP_FALLBACKS[source_name]
        plan.append((source, Path(dest_name)))

    plan.extend(
        [
            (QQPILOT / "target" / triple / "release" / "qqpilot5.exe", Path("data/qqpilot5.exe")),
            (OPTION3 / "target" / triple / "release" / "option3.exe", Path("data/option3.exe")),
        ]
    )
    for dest_name, source_name in DATA_FILES.items():
        plan.append((ROOT / source_name, Path("data") / dest_name))

    # 默认配置以仓库根目录的 config.ini 为准，版本号在复制后自动改写。
    plan.append((ROOT / "config.ini", Path("data/config.ini")))

    # 静态许可证文件夹从仓库 ThirdPartyNotices 收集；旧的 yml 忽略，
    # 改用各项目最新的 bundle-licenses 输出。
    third_party = ROOT / "ThirdPartyNotices"
    for source in sorted(third_party.rglob("*")):
        if source.is_file() and source.suffix.lower() not in (".yml", ".yaml"):
            plan.append(
                (source, Path("ThirdPartyNotices") / source.relative_to(third_party))
            )
    plan.extend(
        [
            (
                QQPILOT / "THIRDPARTYqqpilot5.yml",
                Path("ThirdPartyNotices/THIRDPARTYqqpilot5.yml"),
            ),
            (
                OPTION3 / "THIRDPARTYoption3.yml",
                Path("ThirdPartyNotices/THIRDPARTYoption3.yml"),
            ),
        ]
    )
    return plan


def display_path(path: Path) -> str:
    try:
        return str(path.relative_to(ROOT))
    except ValueError:
        return str(path)


def find_7zip() -> str | None:
    if Path(SEVEN_ZIP).is_file():
        return SEVEN_ZIP
    found = shutil.which(SEVEN_ZIP)
    if found:
        return found
    for env_name in ("ProgramFiles", "ProgramFiles(x86)"):
        base = os.environ.get(env_name)
        if not base:
            continue
        candidate = Path(base) / "7-Zip" / "7z.exe"
        if candidate.is_file():
            return str(candidate)
    return None


def resolve_target(relative: str) -> Path:
    target = (ROOT / relative).resolve()
    release_root = RELEASE_ROOT.resolve()
    if release_root not in target.parents:
        raise RuntimeError(f"目标文件夹必须位于 releaseBuild 目录下: {target}")
    return target


def pack_target(arch: str, relative: str, seven_zip: str) -> None:
    target = resolve_target(relative)
    plan = build_plan(arch)

    missing = sorted({display_path(source) for source, _ in plan if not source.is_file()})
    if missing:
        raise RuntimeError("缺少以下文件（请先编译/生成）：\n  " + "\n  ".join(missing))

    # 从干净目录开始，避免旧版本的残留文件混进发布包。
    if target.exists():
        if target.is_dir() and not target.is_symlink():
            shutil.rmtree(target)
        else:
            target.unlink()
    target.mkdir(parents=True)

    for source, destination in plan:
        destination_path = target / destination
        destination_path.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(source, destination_path)

    # 更新 config.ini 的 version（目标文件夹名去掉架构后缀）。
    config_path = target / "data/config.ini"
    config_text = config_path.read_text(encoding="utf-8")
    version = version_from_target(target)
    config_text, count = re.subn(
        r"(?m)^version\s*=.*$", f"version = {version}", config_text, count=1
    )
    if count != 1:
        raise RuntimeError(f"config.ini 里没有找到 version 配置项: {config_path}")
    config_path.write_bytes(config_text.encode("utf-8"))

    # 空的图片目录也要保留在发布包里。
    (target / "data/Images").mkdir(parents=True, exist_ok=True)

    archive = Path(str(target) + ".7z")
    if archive.exists():
        archive.unlink()
    result = subprocess.run(
        [seven_zip, "a", "-t7z", "-mx=9", "-y", str(archive), target.name],
        cwd=target.parent,
    )
    if result.returncode != 0:
        raise RuntimeError(f"7z 退出码 {result.returncode}")
    if not archive.is_file() or archive.stat().st_size == 0:
        raise RuntimeError(f"压缩包没有生成: {archive}")

    size_mb = archive.stat().st_size / (1024 * 1024)
    print(f"完成: {target}")
    print(f"  文件数: {len(plan)}，压缩包: {archive}（{size_mb:.2f} MB）")


def main() -> int:
    seven_zip = find_7zip()
    if not seven_zip:
        print("找不到 7z.exe，请把它加入 PATH 或修改脚本里的 SEVEN_ZIP。", file=sys.stderr)
        return 1

    failed: list[str] = []
    for arch, relative in TARGETS.items():
        print(f"\n==> {arch}: {relative}")
        try:
            pack_target(arch, relative, seven_zip)
        except (OSError, RuntimeError, subprocess.SubprocessError) as error:
            failed.append(arch)
            print(f"失败: {error}", file=sys.stderr)

    if failed:
        print(f"\n打包失败: {', '.join(failed)}", file=sys.stderr)
        return 1
    print("\n全部打包完成。")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
