# Scano Handoff 文档

> 工作区：`/home/air/项目/原位截图翻译`  
> 需求与架构基准：[docs/requirements.md](docs/requirements.md)、[docs/architecture.md](docs/architecture.md)、[docs/research/T1-glance.md](docs/research/T1-glance.md) ~ [T4-layout.md](docs/research/T4-layout.md)

---

## 1. 当前目标
构建 **Scano**：跨平台（**Linux Fedora 45 GNOME 51 Wayland 一等支持 + X11 + Windows 11**）、纯 Rust 原生轻量（空闲常驻 `< 30MB`）的**原位截图翻译与多源翻译工作台**。对标网易有道覆盖式原位翻译，补齐 Glance 的短板（多套 API Key 配置与回落、离线 OCR/翻译、对比原文、鼠标划选复制译文、多张钉屏贴图、轻量文本浮窗+词典+历史、清晰 7 分页设置）。

---

## 2. 已完成的工作（Phase 1 – Phase 4 + 本机部署验收通过）

全量验证已通过：`cargo test --offline --workspace` **72 / 72 全绿、零警告**，`cargo build --offline --release --bin scano` 已构建并部署至 `~/Applications/Scano/scano`（strip 后 32MB）及 `~/.local/share/applications/scano.desktop`。

| Crate | 核心文件 | 已实现能力 | 测试 |
| :--- | :--- | :--- | :--- |
| **`scano-core`** | `src/config.rs`, `src/ipc.rs`, `src/model.rs`, `src/history.rs`, `src/lang.rs`, `src/layout.rs`, `src/layout/{paint,render,tests}.rs` | TOML 多配置读写/脱敏与含 Key 导入导出、`SecretStore` 抽象；5 种 IPC 帧；浮窗历史持久化（去重/截断/搜索/清空）；智能中英互译（中文→英，其余→中）与英文单词/短语词典判定；**纯 Rust 原位排版管线**（段落聚类+防多栏/列表/分割线误合并、纯色中位数/渐变双线性/复杂扩散背景擦除、Otsu 前景色 + WCAG 4.5 对比度兜底、`cosmic-text` 二分字号**按原文字块尺寸填满+垂直居中**、`swash` 光栅化与 `CharHitBox` UTF-8 划选切片）。 | 15/15 ✅ |
| **`scano-ocr`** | `src/lib.rs`, `src/cloud.rs`, `src/local.rs` | 有道免 Key 图片翻译/OCR、有道智云、百度、腾讯云、顺序回落 `OcrRouter`；**本地离线 OCR (`LocalOarOcrEngine`)**：`oar-ocr 0.11.2` + `ort 2.0.0-rc.15` (`load-dynamic`) 动态加载 `libonnxruntime.so`，首次按需加载 + 空闲 60s 自动卸载释放内存，含 PP-OCR Mobile 模型与运行库按需下载/清理。 | 15/15 ✅ |
| **`scano-translate`** | `src/lib.rs`, `src/bing.rs`, `src/dict.rs`, `src/cloud.rs`, `src/local.rs`, `auth/src/lib.rs` | Google `gtx`、必应 `ttranslatev3`、OpenAI 兼容 LLM、DeepL、有道智云、百度、腾讯、阿里云、有道词典；**本地离线翻译 (`LocalLlamaTranslator`, `LocalNmtTranslator`)**：Ollama/外部服务直连 + 按需托管 `llama-server` 子进程（Linux 自动探测 `/usr/share/vulkan/icd.d/nvidia_icd.x86_64.json` 仅对子进程注入 `VK_DRIVER_FILES`、空闲 180s 自动退出）+ LibreTranslate 兼容 NMT。 | 20/20 ✅ |
| **`scano-platform`** | `src/{capture,ipc,clipboard,tray,secrets,tts,autostart,desktop,hotkeys}.rs` | Wayland `ashpd` 截屏 + X11 `x11rb` + Win `xcap`；Linux UDS 单实例 IPC；`arboard` (`wayland-data-control`) 常驻剪贴板；`ksni` 托盘；`keyring` 密钥环；系统 TTS + MP3 播放；开机自启（默认关）；`xdg-open`；Portal 快捷键注册入口 `try_register_default_portal_shortcuts`。 | 6/6 ✅ |
| **`scano-app`** | `src/{main,pipeline,overlay,pin,popup,settings}.rs` | `iced 0.14` (`tiny-skia`) 无窗口常驻 Daemon + CLI；全屏原位译文覆盖 + 离线 OCR 静默回落与工具栏提示；多张独立钉屏贴图窗；截图取字；轻量文本浮窗（纯 Rust `reqwest` 发音下载）；完整 7 分页设置窗（含离线模型状态检测、OCR 模型一键下载/清理、本地 Ollama/llama-server 快捷添加与 Portal 快捷键注册）。 | 16/16 ✅ |

---

## 3. 关键决策与约束

- **技术栈已锁定**：Rust 2024（本机 `rustc 1.100.0` + `wayland-devel`/`libxkbcommon-devel`/`dbus-devel`/`fontconfig-devel`/`openssl-devel` 已装）；GUI 用 **`iced 0.14` (`iced::daemon` + `tiny-skia`，禁用 `wgpu`)**，MIT 协议、不唤醒 NVIDIA 独显；原位划选复用 `CharHitBox`。
- **原位字号策略（用户明确要求）**：英译中变短时**不锁死在原文字号**，而是放开上限让译文按 `source_bbox` 宽高填满并垂直居中（已实现于 `crates/scano-core/src/layout/render.rs:fit/draw`）。
- **已踩坑与规避**：
  1. Linux 下**严禁引入 `xcap`**（会拉入 `libspa-sys`/`pipewire-devel`/GTK/bindgen）；Linux 坚持 Wayland `ashpd` + X11 纯 Rust `x11rb`，仅 Windows 保留 `xcap`。
  2. 微软 `edge.microsoft.com/translate/auth` 已于 2026-08 下线，必应翻译必须走网页 `ttranslatev3`。
  3. 剪贴板必须由常驻守护进程持有（`wayland-data-control`），否则关窗即丢失。
- **明确不要做的事**：
  - 不写 GNOME Shell 扩展（Wayland 只走标准协议，贴图用独立浮动窗）。
  - 不做划词翻译、不做剪贴板监听；截图翻译不进历史记录。
  - 开机自启默认关闭；安装包不内置离线模型（按需下载至 `~/.local/share/scano/models/`）。
  - 不给日常启动包装塞轮询/诊断逻辑；不要擅自修改用户系统 `gsettings`。
- **Codex CLI 子代理协作规范（本机已验证可用）**：
  - 路径：`/usr/lib/chatgpt/resources/codex`（不在默认 PATH）
  - 命令模板：`/usr/lib/chatgpt/resources/codex exec -m gpt-6.3-astra -c model_reasoning_effort=low -c approval_policy="never" -s workspace-write -C /home/air/项目/原位截图翻译 --skip-git-repo-check "<任务书>"`
  - **沙盒限制**：Codex `workspace-write` 沙盒**断网**且**禁止 `AF_UNIX` bind**。引入新 crate 前由主控先 `cargo fetch` 拉进本地缓存；涉及 UDS IPC 测试由主控在本机终端跑 `cargo test --offline --workspace` 验收。

---

## 4. 当前状态与待实机验证项

- **Git 已初始化并提交**：`main` 分支已包含 Phase 1–3 基线与 Phase 4 离线双引擎提交（本地仓库，按需可用 `gh repo create` 推送远端）。
- **已部署至本机**：`/home/air/Applications/Scano/scano` 与 `~/.local/share/applications/scano.desktop` 已就绪。
- **待实机手测**：
  1. Fedora 45 GNOME 51 Wayland 实机交互手测：`scano capture`（Portal 首次授权、全屏原位排版、对比原文、划选复制、钉出多张贴图）、`scano translate`（浮窗多源卡片/词典）、`scano settings`（离线 OCR 模型联网下载 + 实机离线推理 + 常驻 RSS 核验）。
  2. Windows 11 交叉/本地构建与 DXGI 截屏/置顶贴图验证。

---

## 5. 下一步计划（新对话最优先的 3 步）

1. **Git 基线存档（可选推 GitHub）**：在 `/home/air/项目/原位截图翻译` 执行 `git init`、检查 `.gitignore`、提交 Phase 1–3 基线代码（确认后按需用 `gh repo create` 建私有/公开仓推送）。
2. **Phase 4：离线 OCR + 离线翻译双引擎**：
   - 本地 OCR：`scano-ocr` 接入 `oar-ocr` + `ort`（`load-dynamic` 按需下载 `libonnxruntime.so` 与 PP-OCR Mobile 模型至 `~/.local/share/scano/models/`），在线 OCR 失败/断网时静默回落并在工具栏提示，空闲 60s 自动卸载释放内存。
   - 本地翻译：`scano-translate` 接入 Ollama 直连与按需托管 `llama-server` 子进程（Linux 双显卡仅对子进程注入 `VK_DRIVER_FILES=/usr/share/vulkan/icd.d/nvidia_icd.json` 跑 GTX 1650 Vulkan，空闲自动退出释放显存）；可选轻量 CPU NMT。
   - 打通设置页「离线模型」分区的下载/状态管理。
3. **Phase 5：Release 构建、实机验收与本机部署**：
   - `cargo build --release --bin scano` 并压测空闲常驻 RSS（目标 `< 30MB`）与实机 Wayland 交互（截图、原位填满排版、划选复制、多张贴图、浮窗、设置页）；
   - 部署至 `~/Applications/Scano/` 并写入 `~/.local/share/applications/scano.desktop`（绑定 AppID 使 GNOME Portal 截屏权限永久静默，运行 `update-desktop-database ~/.local/share/applications`）。
