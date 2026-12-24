# Scano

跨平台原位截图翻译、文本翻译、OCR 取字与贴图桌面工具（基于 Rust，原生支持 **Windows 10/11** 与 **Linux Wayland**）。

Cross-platform in-place screenshot translation, text translation, OCR, and screen-pinning desktop application written in Rust (Windows 10/11 & Linux Wayland).

## 核心特性 / Features

- **原位截图翻译（In-place Screenshot Translation）**：框选屏幕任意区域，自动擦除原文背景并将译文按原字号、行距与版式无缝回填；支持快捷键贴图、跨段划选复制原/译文、右键切换原/译文对比以及贴图后实时切换翻译引擎。
- **超高速本地 GPU OCR（Local GPU-Accelerated OCR）**：
  - 内置 **PP-OCRv6 Small** + 并行 **PP-DocLayout-M** 视觉版面分析（AI 智能分段 + 几何聚类兜底）。
  - 自研独立 DET / REC 推理管线：纯 Rust **GPU 端 CTC ArgMax / ReduceMax**（显存回传由 ~140 MB 压至 ~15 KB）、固定阶梯宽度分桶、4K 高分屏 DET 分辨率自适应上限、**长图首段优先流式渲染**。
  - Windows 自动启用 **DirectML GPU**，Linux 通过独立 `_ocr_worker` 子进程在 **Vulkan WebGPU 独显** 上运行（主界面锁定集显，空闲 10 分钟自动退出释放显存，框选期异步预热）。
  - **免代理国内高速下载**：模型走 ModelScope 魔搭社区，ONNX Runtime 运行时优先走阿里云 / 清华 TUNA / 华为云国内镜像并自动回退官方源。
- **极简 1+1 文本翻译与词典（Text Translation & Dictionary）**：
  - 支持 18+ 主流语言，内置免 Key 翻译源（火山翻译、必应、Google、有道、腾讯交互翻译等）及自定义大模型（OpenAI 兼容接口）/ DeepL / 云端 API，支持多免费源竞速、连接池复用与 512 条内存缓存。
  - 集成剑桥词典、有道词典与离线 **ECDICT**（`stardict.db`）词库，内置 Microsoft Edge Neural 真人级语音朗读（TTS）。
- **截图识字（Screenshot OCR）**：识别结果自动写入剪贴板，同时弹出可编辑文本框方便二次校对或一键转入翻译。
- **贴图（Screen Pinning）**：类 PixPin 极简贴图交互，支持无边框聚焦/失焦阴影、像素级圆角、滚轮缩放、双击关闭与快速导出保存。
- **原生轻量体验**：三档网络代理（直连 / 系统代理 / 自定义代理）、单实例锁、系统托盘常驻、统一系统默认无衬线字体；Windows 采用单 HWND + DX12 DirectComposition 零闪烁透明渲染。

## 下载与安装 / Download & Install

所有预编译安装包均通过 [GitHub Actions](.github/workflows/release.yml) 从本仓库公开源码自动构建并发布在 [GitHub Releases](https://github.com/zephyr011111/scano/releases)：

| 平台 | 安装包 | 说明 |
|---|---|---|
| **Windows 10/11 (x64)** | `scano-<ver>-windows-x64.exe` / `.zip` | 免安装绿色单文件，双击即用 |
| **Fedora / RHEL / openSUSE (x64)** | `scano-<ver>-1.x86_64.rpm` | `sudo dnf install ./scano-<ver>-1.x86_64.rpm` |
| **Debian / Ubuntu (x64)** | `scano-<ver>_amd64.deb` | `sudo apt install ./scano_<ver>_amd64.deb` |
| **Linux 通用便携版 (x64)** | `scano-<ver>-linux-x64` | `chmod +x scano-<ver>-linux-x64 && ./scano-<ver>-linux-x64` |

> **Windows 首次运行提示**：当前开源版本暂未购买商业代码签名证书，首次下载或运行 `.exe` 时浏览器或 Windows SmartScreen 可能弹出「未知发布者」提示，可核对发布页附带的 `.sha256` 校验值后选择「保留 / 仍要运行」。

## 从源码构建 / Build from Source

```bash
# 运行全部单元测试
cargo test --workspace

# 构建 Release 版本
cargo build --release --bin scano
```

Linux 编译依赖（Fedora 45 示例）：

```bash
sudo dnf install wayland-devel libxkbcommon-devel dbus-devel fontconfig-devel openssl-devel pkgconf-pkg-config
```

## 隐私与构建透明 / Privacy & Transparency

- **零遥测**：Scano 不收集任何使用统计或遥测数据，网络请求仅在用户主动触发在线翻译、词典查词、TTS 朗读或下载本地 OCR 模型时发生。
- **完全离线可用**：在设置页一键下载本地 OCR 模型后，截图识字可完全离线运行。

## License

MIT License — see [LICENSE](LICENSE).
