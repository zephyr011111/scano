<p align="center">
  <img src="assets/scano.svg" width="96" height="96" alt="Scano icon" />
</p>

<h1 align="center">Scano</h1>

<p align="center">
  轻量、跨平台的原生原位截图翻译、双栏文本翻译、OCR 取字与贴图桌面工具<br/>
  基于 Rust + iced 0.14 构建 · 支持 <strong>Windows 10/11</strong> 与 <strong>Linux (Wayland / X11)</strong>
</p>

<p align="center">
  <a href="https://github.com/zephyr011111/scano/releases/latest"><img src="https://img.shields.io/github/v/release/zephyr011111/scano?style=flat-square&color=3482FF" alt="Latest Release" /></a>
  <img src="https://img.shields.io/badge/Platform-Windows%2010%2F11%20%7C%20Linux-4B5563?style=flat-square" alt="Platform" />
  <img src="https://img.shields.io/badge/Written%20in-Rust-DEA584?style=flat-square&logo=rust&logoColor=white" alt="Rust" />
  <a href="LICENSE"><img src="https://img.shields.io/github/license/zephyr011111/scano?style=flat-square" alt="License" /></a>
</p>

---

## 核心特性

- **原位截图翻译**：框选屏幕任意区域，自动擦除原文背景并将译文按原字号、行距与结构（含段首 `【...】` / 章节小标题加粗）无缝回填；支持圆角选框与锚点指示、渐显滑移浮动功能栏、右键/空格对比原译文、跨段划选复制、实时切换翻译源，以及一键转贴图或主窗口。
- **独立子进程本地 GPU OCR**：
  - 内置 **PP-OCRv6 Small** + 并行 **PP-DocLayout-M** 视觉版面分析（AI 分段 + 几何聚类兜底）。
  - 自研 DET / REC 推理管线：纯 Rust **GPU 端 CTC ArgMax / ReduceMax**、固定阶梯宽度分桶、长图首段优先流式渲染。
  - **独立 `_ocr_worker` 子进程隔离**：Windows 使用 **DirectML**（空闲 3 分钟自动退出回收显存/内存，12s 硬超时自动熔断回退 CPU）；Linux 使用 **Vulkan WebGPU**（空闲 10 分钟自动退出，主界面锁定集显）。
  - **免代理国内高速下载**：模型走 ModelScope，ONNX Runtime 运行时优先国内镜像并自动回退官方源。
- **1+1 双栏文本翻译与词典**：
  - 支持 18 种常用语言及自动检测，两侧统一 `1.65` 舒展行距与独立段距；内置 512 条内存缓存与多免费源并发竞速。
  - 集成剑桥词典、有道词典与离线 **ECDICT**（`stardict.db`）词库，含音标、词性释义、词形变化与双语例句。
  - 语音朗读优先级：词典原生音频 → Microsoft Edge Neural TTS → Bing 网页 TTS → 系统 TTS。
- **截图识字（OCR）**：识别结果自动写入剪贴板，同时弹出可编辑窗口方便校对或一键转入双栏翻译。
- **贴图（Screen Pinning）**：无边框悬浮窗口，支持聚焦/失焦阴影色与圆角自定义、滚轮缩放、空白处拖拽、跨段划选复制、双击关闭、右键切换原译文、热切换翻译源与另存 PNG（默认保存至系统图片目录下的 `Scano` 文件夹）。
- **Miuix Light 桌面界面与精细化设置**：
  - `#F7F7F7` 浅灰画布 + 无框白卡 + 澎湃蓝（`#3482FF`）视觉体系；Windows 采用单 HWND 原生选区与 SDF 抗锯齿功能栏，Wayland 下透明圆角阴影无白缝。
  - **界面缩放（80%–125%）**：主窗口、设置页、识字窗及双端浮动功能栏同步等比缩放，截图与贴图图像始终保持 1:1 物理像素。
  - **翻译源管理**：按住左侧手柄拖动实时排序；自定义源支持编辑回填 API Key 与显隐切换；启用列表统一「停用」，进入停用区后再执行彻底「删除」（同步清理系统密钥环）。
  - **历史记录**：支持关键词搜索、一键清空与悬停单条删除，主窗口与设置页实时同步。
  - 三档网络代理（系统代理 / 直连 / 自定义）、单实例锁、系统托盘常驻、按需开机自启。

---

## 下载与安装

所有预编译包均由 [GitHub Actions](.github/workflows/release.yml) 从公开源码自动构建并发布于 [GitHub Releases](https://github.com/zephyr011111/scano/releases)：

| 平台 | 文件 | 安装 / 运行方式 |
| :--- | :--- | :--- |
| **Windows 10/11 (x64)** | `scano-<ver>-windows-x64.exe` / `.zip` | 免安装绿色单文件，双击即用 |
| **Fedora / RHEL / openSUSE (x64)** | `scano-<ver>-1.x86_64.rpm` | `sudo dnf install ./scano-<ver>-1.x86_64.rpm` |
| **Debian / Ubuntu (x64)** | `scano-<ver>_amd64.deb` | `sudo apt install ./scano_<ver>_amd64.deb` |
| **Linux 便携版 (x64)** | `scano-<ver>-linux-x64` | `chmod +x scano-<ver>-linux-x64 && ./scano-<ver>-linux-x64` |

> **Windows 首次运行提示**：开源版本未购买商业代码签名证书，首次运行 `.exe` 时浏览器或 SmartScreen 可能提示「未知发布者」。请核对发布页提供的 `.sha256` 校验值后选择「保留 / 仍要运行」。

---

## 快捷键与 CLI

### 默认快捷键

| 作用范围 | 功能 | Windows 默认 | Linux 说明 |
| :--- | :--- | :--- | :--- |
| 全局 | 截图翻译 | `Ctrl+Q` | 在桌面设置中绑定 `scano capture` |
| 全局 | 截图识字 | `Alt+Q` | 在桌面设置中绑定 `scano ocr` |
| 全局 | 文本翻译窗口 | `Alt+W` | 在桌面设置中绑定 `scano translate` |
| 截图结果悬浮层 | 翻译后贴图 | `Ctrl+W` | `Ctrl+W`（可在设置页改为单键或组合键） |
| 截图结果悬浮层 | 转到主窗口 | `Ctrl+E` | `Ctrl+E`（可在设置页改为单键或组合键） |
| 截图结果悬浮层 | 对比原文 / 译文 | `Space` | `Space` |
| 截图结果悬浮层 | 关闭 | `Esc` / 右键 | `Esc` / 右键 |

> GNOME / Wayland 用户可在 **设置 → 快捷键** 直接复制自定义快捷键命令，或点击授权 Wayland 截屏权限以支持静默截图。

### 命令行参数

```bash
scano daemon      # 启动后台驻留进程（Linux 无参数默认等同此项）
scano capture     # 触发截图翻译
scano ocr         # 触发截图识字
scano translate   # 打开 / 切换文本翻译主窗口（Windows 无参数默认等同此项）
scano settings    # 打开设置窗口
scano quit        # 退出运行中的 Scano
```

---

## 支持的翻译源与识别引擎

- **免 Key 内置翻译源**：火山翻译、必应翻译、有道截图一体化、有道网页翻译、哔哩哔哩翻译、Google 翻译、微软翻译、Yandex 翻译（默认启用部分直连稳定源，其余可在设置页「已停用翻译源」一键启用）。
- **自定义 / 云端 API**：OpenAI 兼容大模型（自定义 Base URL / Model / 系统提示词）、DeepL、有道智云、百度翻译、腾讯云翻译、阿里云翻译。
- **文字识别引擎**：有道在线识别（免 Key）、本地极速识别（PP-OCRv6 Small，需在「离线能力」下载）、有道智云识别、百度云识别、腾讯云识别。

> API 密钥仅保存在操作系统密钥环（Linux Secret Service / Windows Credential Manager），不会写入明文 `config.toml`。导出配置时默认脱敏，亦可按需选择含密钥导出。

---

## 数据与离线文件位置

| 内容 | Linux | Windows |
| :--- | :--- | :--- |
| 配置文件 | `~/.config/scano/config.toml` | `%APPDATA%\Scano\config.toml` |
| 翻译历史 | `~/.config/scano/history.json` | `%APPDATA%\Scano\history.json` |
| 本地 OCR 模型 | `~/.local/share/scano/models/ocr/` | `%LOCALAPPDATA%\Scano\models\ocr\` |
| 离线词库 ECDICT | `~/.local/share/scano/stardict.db` | `%LOCALAPPDATA%\Scano\stardict.db` |
| 默认保存截图目录 | `~/Pictures/Scano/` | `%USERPROFILE%\Pictures\Scano\` |

将开源 ECDICT 的 `stardict.db` 放入上方路径后即可 0ms 离线查词。

---

## 从源码构建

### Linux 构建依赖

- **Fedora**：
  ```bash
  sudo dnf install wayland-devel libxkbcommon-devel dbus-devel fontconfig-devel openssl-devel pkgconf-pkg-config
  ```
- **Debian / Ubuntu**：
  ```bash
  sudo apt install libwayland-dev libxkbcommon-dev libdbus-1-dev libfontconfig1-dev libssl-dev pkg-config rpm
  ```

### 测试与编译

```bash
# 运行全工作区单元测试
cargo test --workspace

# 编译 Release 版本
cargo build --release --bin scano
```

---

## 项目结构

```text
├── crates/
│   ├── scano-core/           # 纯逻辑：配置、历史、语言映射、版面聚类/擦除/排版/划选
│   ├── scano-translate/      # 多源翻译、剑桥/有道/ECDICT 词典、Edge Neural TTS
│   │   └── auth/             # 云端签名（有道 v3 / 腾讯 TC3 / 百度 OAuth）与统一代理
│   ├── scano-ocr/            # 云端 OCR 与本地 PP-OCRv6 / DocLayout / _ocr_worker
│   ├── scano-platform/       # 截屏、单实例 IPC、热键、托盘、剪贴板、密钥环、TTS
│   ├── scano-win/            # Windows 原生 Win32/DXGI 截屏与单 HWND SDF 悬浮层
│   └── scano-app/            # 桌面主程序与 Miuix Light 界面组件
├── patches/                  # 定点上游补丁（iced_winit / iced_wgpu / ort）
├── assets/                   # 应用图标（scano.svg / scano.ico）与 desktop 文件
├── docs/architecture.md      # 架构与工程维护指南
└── CHANGELOG.md              # 版本变更记录
```

更多实现细节与平台约束见 [架构文档](docs/architecture.md) 与 [更新日志](CHANGELOG.md)。

---

## 隐私说明

- **零遥测**：Scano 不收集任何使用统计、崩溃上报或遥测数据。
- **按需联网**：网络请求仅在你主动触发在线翻译、词典查词、TTS 朗读或下载本地 OCR 模型时发生。
- **支持纯离线识字与查词**：下载本地 OCR 模型并放置 `stardict.db` 后，截图识字与离线英汉查词全程无需联网。

## License

MIT License — see [LICENSE](LICENSE).
