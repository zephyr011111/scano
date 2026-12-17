# Scano Rust 技术栈可行性调研报告

**核心结论**：Scano 采用纯 Rust + 轻量级 GUI 架构在 **Linux（Fedora 45 / GNOME 51 / Wayland & X11）+ Windows 11** 平台完全可行，且能满足空闲内存 < 30MB 的目标。但原定首选 **`iced` 在 Wayland 多屏覆盖窗与鼠标划选文本上存在显著短板**，更推荐 **`Slint`（Software Renderer）** 作为 GUI 基座，配合 **`ashpd`（Wayland）+ `xcap`（X11/Win）** 截屏、**`ort` + `oar-ocr`** 本地 OCR。

---

## 1. GUI 框架（`iced 0.14` 深度评估与替代对比）

* **主候选信息**：`iced` 截至 2026 年底最新稳定版为 **`0.15.2`**（指定基线为 `0.14.2`，2026-09 发布）；核心仓库 `https://github.com/iced-rs/iced`；风险等级：**高**（针对 Wayland 多屏覆盖与划选复制需求）。
* **关键 API 与能力核查**：
  * **后台常驻与多窗口**：`iced::daemon(title, update, view)` 支持无窗口启动并在运行期通过 `iced::window::open(Settings)` 动态创建/销毁多个窗口；关闭所有窗口后进程保持常驻。
  * **无边框全屏覆盖窗（多屏 & Wayland HiDPI）**：`window::Settings { decorations: false, transparent: true, level: window::Level::AlwaysOnTop, .. }` 配合 `window::change_mode(id, Mode::Fullscreen)`。**硬伤**：纯标准 Wayland 协议不允许普通客户端指定窗口跨屏坐标或强行覆盖所有显示器（`xdg-shell` 限制），多显示器只能依赖 compositor 自动放置或为每个 Output 独立请求全屏，且分数缩放（如 125%/150%）下 `tiny-skia` 软件光栅化全屏帧开销显著。
  * **冻结截图叠加译文层**：通过 `iced::widget::stack` 底层铺 `Image::new(handle)`（冻结截图），上层叠加 `Canvas` 或自定义 `Widget` 按 OCR 边界框绝对坐标绘制半透明背景与译文，完全可行。
  * **鼠标划选复制译文（重点瓶颈）**：`iced 0.14/0.15` 官方内置 `Text` 组件**不支持**鼠标拖拽跨行高亮选区与部分复制；`TextEditor` 虽支持选区但偏重完整编辑器且绑定了编辑状态。若基于底层 `cosmic_text::Buffer` 自研只读划选控件，需自行实现鼠标坐标到 `cosmic_text::Cursor`（`hit(x, y)`）映射、选区矩形计算（`LayoutRun` 逐行切片绘制高亮背景）、以及与 `iced` 布局/滚动/DPI 缩放的对齐，工程复杂度高，且需注意 `cosmic-text` 几何断言边界问题。
  * **剪贴板写入文本与图片**：`iced::clipboard::write` 仅支持纯文本。写入截图（RGBA 字节）需引入 `arboard`（`3.7.0`）调用 `Clipboard::set_image(ImageData)`；注意 Linux Wayland 下需启用 `arboard` 的 `wayland-data-control` 特性（依赖 `wl-clipboard-rs`），否则后台进程在窗口关闭后剪贴板所有权会丢失。
  * **窗口失焦事件**：通过 `iced::event::listen_with` 监听 `iced::Event::Window(window::Event::Unfocused)` 即可触发浮窗自动隐藏（Win11/X11 稳定，Wayland 下当系统弹窗或快捷键抢占焦点时同样触发）。
  * **窗口置顶（`Level::AlwaysOnTop`）**：Windows 11（`HWND_TOPMOST`）与 X11（`_NET_WM_STATE_ABOVE`）生效；**标准 Wayland 协议不支持客户端自声明全局置顶**，GNOME 51 会直接忽略 `AlwaysOnTop` 请求，仅在窗口获得激活焦点时处于顶层。
  * **`tiny-skia` 空闲内存与性能**：关闭 `wgpu` 仅启用 `tiny-skia` 特征可避免加载 Vulkan/OpenGL 驱动栈（节省 ~50–100MB 显存/内存开销），无窗口后台常驻内存可控制在 **15–25MB**；但 `iced` 默认不加载系统字体，打包内嵌 CJK 字体会额外增加约 15–25MB 常驻内存，且 `tiny-skia` 遇 4K/多屏全屏重绘时 CPU 帧耗时明显高于 GPU。
* **替代方案对比建议（推荐 `Slint`）**：
  * **`Slint`（`1.19.1`，`https://github.com/slint-ui/slint`）—— 首选替代**：支持纯 CPU 软件渲染器（`SoftwareRenderer`），社区实测纯 CPU 渲染桌面常驻内存仅约 **30MB**（比同款 `egui` 方案降低 4.5 倍）；声明式 `.slint` 语法极易在底图上用 `for box in ocr_blocks` 绑定绝对坐标译文卡片；内置 `TextInput { read-only: true; }` 原生支持鼠标划选、高亮与 `Ctrl+C` 复制，无需手写 `cosmic-text` 选区算法（GPLv3 开源免费，闭源可申请免费商用授权）。
  * **`egui` / `eframe`（未验证具体 2026 小版本号，`https://github.com/emilk/egui`）—— 不推荐**：虽内置 `Label::selectable` 支持划选复制，但强依赖 GPU 上下文（`glow`/`wgpu`），加载显卡驱动栈后空闲内存普遍在 **100–135MB** 以上，无法满足 `< 30MB` 基线。

---

## 2. Wayland 截屏

* **推荐方案**：`ashpd`（截至 2026 年底最新稳定版 **`0.14.1`**，Fedora 45/46 仓库亦同步跟进 `0.13.11+` / `0.14.x`）。
* **关键 API**：`ashpd::desktop::screenshot::Screenshot::request().interactive(false).modal(true).send().await?.response()?.uri()`。
* **官方文档/仓库**：`https://docs.rs/crate/ashpd/latest` / `https://github.com/bilelmoussaoui/ashpd`。
* **风险等级**：**中**。
* **GNOME 48~51 实际行为与坑点**：
  * **首次授权与持久化**：在 GNOME 48~51 + `xdg-desktop-portal-gnome` 下，首次调用 `interactive(false)` 会弹出系统级权限确认对话框（“允许应用截取屏幕”）；用户点击允许后，权限会持久化写入 `org.freedesktop.impl.portal.PermissionStore`（按应用 AppID 绑定），**后续触发完全静默无弹窗**。**关键前提**：非 Flatpak 运行的原生二进制必须安装对应的 `.desktop` 文件（如 `com.scano.App.desktop`）并匹配进程桌面标识，否则 Portal 无法识别稳定 AppID，可能每次调用都重复弹窗。
  * **多显示器返回**：`Screenshot` portal（`interactive=false`）返回的是**包含所有物理显示器逻辑排列的完整合成大图（拼图）**的 `file://` URI（临时 PNG 文件，读取后需自行清理），而非按单屏拆分；多屏缩放不一致时，拼图坐标系与窗口局部坐标存在换算偏差风险。

---

## 3. 全局快捷键

* **推荐方案**：Linux Wayland 采用 **`ashpd` `GlobalShortcuts` + 单实例 CLI（Unix Domain Socket）双轨制**；Windows 11 采用 **`global-hotkey`**。
* **crate 版本与仓库**：
  * `ashpd` **`0.14.1`**（`https://docs.rs/crate/ashpd/latest`）
  * `global-hotkey` **`0.8.x`**（截至 2026 年底最新稳定版，修复了 Windows 按键高 CPU 占用并支持 F13–F24；`https://docs.rs/global-hotkey/latest`）
* **关键 API**：
  * Linux：`ashpd::desktop::global_shortcuts::GlobalShortcuts`（`create_session`、`bind_shortcuts`、`receive_activated`）；单实例 UDS：`tokio::net::UnixListener` / `std::os::unix::net::UnixListener`。
  * Windows：`GlobalHotKeyManager::new()`、`HotKey::new(Some(Modifiers::ALT), Code::KeyQ)`、`manager.register(hotkey)`、`GlobalHotKeyEvent::receiver()`。
* **风险等级**：**低**（UDS 后备方案兜底后）。
* **平台现状分析**：
  * **GNOME 51 现状**：`xdg-desktop-portal-gnome` 已支持 `GlobalShortcuts` 后端，首次绑定会弹出 GNOME 系统快捷键授权弹窗。但在 GNOME 环境中，未打包为 Flatpak 或缺少合规 `.desktop` 身份的原生进程仍可能遇到注册拒绝或热键冲突提示。
  * **CLI + UDS 后备方案（强烈建议作为 Linux 一等公民路径）**：常驻进程监听 `$XDG_RUNTIME_DIR/scano.sock`；用户执行 `scano capture` 时，CLI 进程连接 Socket 发送 `CAPTURE` 指令后立即退出（耗时 < 2ms）。用户只需在 GNOME“设置 → 键盘 → 自定义快捷键”中绑定 `scano capture`，零兼容性风险、无弹窗干扰，且完美契合 GNOME 用户习惯。

---

## 4. X11 与 Windows 截屏

* **推荐方案**：`xcap`（截至 2026 年底最新稳定版 **`0.9.8`**）；备选：`pinray`（2026 年新出捕获库，若需更完整的 stride/像素格式元数据可评估）。
* **关键 API**：`xcap::Monitor::all()`、`Monitor::from_point(x, y)`、`monitor.capture_image()`（返回 `image::RgbaImage`）、`monitor.scale_factor()`。
* **官方文档/仓库**：`https://github.com/nashaofu/xcap` / `https://docs.rs/xcap`。
* **风险等级**：**低**。
* **多屏、DPI 与性能表现**：
  * **Windows 11**：底层基于 DXGI Desktop Duplication / WGC（启用 `wgc` 特性）与 GDI 兜底，单次 4K 截屏耗时约 **15–35ms**；`Monitor::all()` 按物理像素输出，多屏异构 DPI（如主屏 150% + 副屏 100%）下能准确返回各自物理分辨率与 `scale_factor`。
  * **Linux X11**：基于 `xcb` / `xrandr`，单屏截取耗时 **10–25ms**，稳定可靠。（注：`xcap` 虽声明支持 Wayland，但底层仍走 Portal/PipeWire 录制流，对单帧截图场景不如直接用 `ashpd` 轻量可控）。

---

## 5. 系统托盘

* **推荐方案**：Windows 11 与 Linux 统一封装层 **`tray-icon`**（内部在 Linux 自动桥接 `ksni`），或 Linux 直接使用 **`ksni`** + Windows 使用 **`tray-icon`**。
* **crate 版本与仓库**：
  * `tray-icon` **`0.26.1`**（2026-10 发布，`https://lib.rs/crates/tray-icon`）
  * `ksni` **`0.3.7`**（2026-10 发布，`https://lib.rs/crates/ksni`）
* **关键 API**：
  * `tray-icon`（Linux 启用 `features = ["ksni"]`，关闭默认的 `libappindicator` 以剥离 GTK3 依赖）：`TrayIconBuilder::new().with_menu(...).with_icon(...).build()`，`TrayIconEvent::receiver()`、`MenuEvent::receiver()`。
  * `ksni`（`features = ["async-io"]` 或 `["blocking"]`）：实现 `ksni::Tray` trait 并调用 `service.spawn()`。
* **风险等级**：**中**（GNOME 环境扩展依赖）。
* **事件循环与 GNOME 适配细节**：
  * **事件循环集成**：`ksni` 后端通过 `zbus` 运行在独立后台线程，不阻塞 GUI 主线程；Windows 端 `tray-icon` 依赖 Win32 消息循环（与 `iced` / `Slint` 的 `winit` 事件循环天然兼容）。
  * **GNOME 51 限制**：上游 GNOME Shell 默认无系统托盘区，Fedora Workstation 用户通常需安装 `AppIndicator and KStatusNotifierItem Support` 扩展才能看到图标；若用户未装扩展，Scano 必须确保托盘创建失败时不 panic，并可通过 `scano settings` CLI 命令或快捷键打开主界面。

---

## 6. 本地离线 OCR

* **推荐方案**：**`oar-ocr`**（基于 `ort` 2.x 的纯 Rust 完整 PP-OCR 封装）或 **`ort` + 自写前后处理**（加载 PaddleOCR / RapidOCR ONNX 模型）。
* **crate 版本与仓库**：
  * `oar-ocr` **`0.11.0`**（2026-11 发布，`https://github.com/greatv/oar-ocr` / `https://docs.rs/crate/oar-ocr/latest`）
  * `ort` **`2.0.0-rc.15+`**（2026 年底仍以 `2.0.0-rc.x` 迭代，稳定版 1.x 已过时；`https://github.com/pykeio/ort`）
  * 其他对比：`rapidocr-core` / `paddle-ocr-rs`（未验证 2026 活跃度，社区生态已明显向 `oar-ocr` 集中）。
* **关键 API**：`OAROCRBuilder::pp_ocrv6(PpOcrV6Size::Small)`（亦兼容 PP-OCRv4/v5 ONNX 权重）、`ocr.predict(&image)`（返回文本内容与四点/矩形坐标框）。
* **风险等级**：**低**。
* **体积、性能与跨平台分发分析**：
  * **模型体积**：PP-OCRv4/v5 Mobile（Det + Rec + Cls + 字典）总计仅约 **12MB – 18MB**，按需下载极快。
  * **CPU 推理耗时**：普通 1080p 局部截图（5–15 行文字）在现代 x86_64 CPU（开启 AVX2/OneDNN）下单次端到端耗时约 **80ms – 220ms**；建议采用**按需加载 + 空闲 60s 自动卸载 `Session`** 策略，确保空闲常驻内存不超标。
  * **`ort` 动态库分发（重要）**：避免将 ONNX Runtime 静态链接进主程序（会使安装包膨胀 40MB+）。启用 `ort` 的 `load-dynamic` 特性，首次下载 OCR 模型时同步拉取对应平台的 `libonnxruntime.so` / `onnxruntime.dll`（约 15–25MB）至用户数据目录，并通过 `ort::init_from(dylib_path)` 动态加载。

---

## 7. 本地离线翻译

* **推荐方案**：**主力方案采用本机 `llama-server` / `Ollama` HTTP API（加载 Qwen2.5/Qwen3-1.5B/3B 或 Gemma-3-4B 量化模型）**；**纯 CPU 轻量备选采用 `candle-transformers` 跑 MarianMT/OPUS-MT**（不建议手写 `ort` MarianMT 自回归解码）。
* **crate 版本与仓库**：
  * `candle-core` / `candle-transformers`（2026 活跃维护，`https://github.com/huggingface/candle`）
  * `tokenizers`（HuggingFace 官方 Rust tokenizer，具体 2026 最新小版本号未验证，`https://github.com/huggingface/tokenizers`）
  * `reqwest`（HTTP 客户端，用于对接本地 `llama-server` / `Ollama`）
* **关键 API**：
  * `llama-server` 兼容 OpenAI `/v1/chat/completions` 接口；子进程托管使用 `tokio::process::Command` + `kill_on_drop(true)`。
  * `candle-transformers::models::marian::{MTModel, Config}` 配合 `tokenizers::Tokenizer::from_file(...)`。
* **风险等级**：**中**。
* **技术细节与双显卡坑点**：
  * **OPUS-MT / MarianMT 的 ONNX 痛点**：MarianMT 是 Encoder-Decoder 自回归模型，导出为 ONNX 后包含 `encoder`、`decoder` 和 `decoder_with_past`（KV Cache 管理）多个子图，纯 Rust 用 `ort` 手写 Beam Search / Greedy 解码与 KV Cache 拼接代码量巨大且极易出错。若必须跑纯内置小模型（~300MB），直接复用 `candle-transformers` 现成的 `marian` 模型实现或选用 Helsinki-NLP `opus-mt-en-zh` / `zh-en`（需注意 SentencePiece 分词器对双语模型的兼容映射）更为稳妥。
  * **本地 `llama-server` 按需托管**：截图翻译触发后再拉起 `llama-server` 进程（1.5B Q4_K_M 模型仅占 ~1.2GB 显存/内存，首字延迟 < 100ms），空闲 N 分钟自动 `child.kill()` 释放全部资源，零常驻内存负担。
  * **Linux 双显卡 `VK_DRIVER_FILES` 定向独显**：完全可行。在启动 `llama-server` 子进程时注入环境变量 `Command::new("llama-server").env("VK_DRIVER_FILES", "/usr/share/vulkan/icd.d/nvidia_icd.json")`（或 `radeon_icd.x86_64.json`，需在设置页枚举 `/usr/share/vulkan/icd.d/*.json` 供用户勾选），即可强制 Vulkan 后端跳过 Intel/AMD 核显、精准跑在独显上。

---

## 8. 基础能力组件

| 能力 | 推荐 crate | 截至 2026 年底最新稳定版本 | 关键 API | 官方仓库 / 文档 | 风险等级 |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **系统密钥环** | `keyring` | **`4.2.0`**（2026-08 发布；`keyring-core` `1.0.1`） | `Entry::new(service, user)`、`set_password`、`get_password` | `https://github.com/open-source-cooperative/keyring-rs` / `https://lib.rs/crates/keyring` | **低**（注意 Linux 需确保 `gnome-keyring-daemon` 运行） |
| **TOML 配置** | `serde` + `toml` | 未验证精确小版本号（`serde` `1.0.x`、`toml` `0.8.x`/`0.9.x`） | `toml::from_str::<Config>(&s)`、`toml::to_string_pretty(&cfg)` | `https://github.com/toml-rs/toml` | **低** |
| **HTTP 客户端** | `reqwest` | 未验证精确小版本号（`0.12.x`/`0.13.x`） | `Client::builder().use_rustls_tls().build()`（禁用 `default-features` 避免 OpenSSL 依赖） | `https://github.com/seanmonstar/reqwest` | **低** |
| **本地语种检测** | `lingua`（备选 `whatlang`） | `lingua` **`1.8.0`**（2026-03 发布，FST 压缩模型大幅降内存）；`whatlang` 未验证精确版本 | `LanguageDetectorBuilder::from_languages(&[English, Chinese, Japanese, ...]).build().detect_language_of(text)` | `https://github.com/pemistahl/lingua-rs` | **低**（短文本/OCR 碎片场景 `lingua` 准确率远高于 `whatlang`，务必按需只加载 5–8 种常用语言以控制内存） |
| **开机自启** | `auto-launch` | **`0.6.0`**（2026-01 发布） | `AutoLaunchBuilder::new().set_app_name(...).set_app_path(...).build()?.enable()` | `https://github.com/zzzgydi/auto-launch` | **低**（Linux 默认写入 `~/.config/autostart/*.desktop`，Windows 写入 `HKCU\...\Run`） |
| **系统 TTS** | `tts`（备选 `tts-rs` / `any-tts` 离线神经 TTS） | `tts` crate（未验证 2026 新版本，底层调 Win32 SAPI 与 Linux `speech-dispatcher`）；纯离线神经 TTS 可选 `tts-rs` **`2026.2.3`**（Kokoro ONNX） | `Tts::default()?.speak(text, false)` | `https://github.com/ndouglas/tts` / `https://crates.io/crates/tts-rs` | **中**（Fedora 45 默认未必预装 `speech-dispatcher` 语音包，调用失败时需优雅降级提示） |

---

## 报告总结

### 1. 技术选型汇总表

| 能力 | 推荐方案 | crate@版本 | 风险(高/中/低) | 关键备注 |
| :--- | :--- | :--- | :--- | :--- |
| **GUI 框架** | Slint（纯 CPU 软件渲染器，替代 `iced`） | `slint@1.19.1`（原候选 `iced@0.14.2`） | **高**（`iced`）/ **中**（`Slint`） | `iced` 缺原生划选复制组件且 Wayland 多屏覆盖受限；`Slint` 软件渲染常驻约 30MB 且内置只读划选文本 |
| **Wayland 截屏** | XDG Desktop Portal Screenshot | `ashpd@0.14.1` | **中** | 需安装合规 `.desktop` 绑定 AppID 以持久化静默授权；多屏返回全桌面拼图 |
| **全局快捷键** | UDS 单实例 CLI + GNOME 自定义快捷键（辅以 Portal/Win32） | `ashpd@0.14.1` + `global-hotkey@0.8.x` | **低** | Linux 下 `scano capture` 走 Unix Socket 唤醒零兼容风险；Win11 用 `global-hotkey` |
| **X11/Win 截屏** | 原生屏幕捕获库 | `xcap@0.9.8` | **低** | 支撑 Win11（DXGI/WGC）与 Linux X11，精准获取多屏物理像素与 DPI 缩放比 |
| **系统托盘** | StatusNotifierItem + Win32 Tray | `tray-icon@0.26.1` + `ksni@0.3.7` | **中** | Linux 启用 `ksni` 去掉 GTK3 依赖；GNOME 51 需用户装 AppIndicator 扩展，缺失时需静默降级 |
| **本地离线 OCR** | ONNX Runtime + PP-OCRv4/v5/v6 | `oar-ocr@0.11.0` + `ort@2.0.0-rc.15+` | **低** | 动态加载 `onnxruntime` 运行库，模型仅 ~15MB；推理完空闲自动卸载释放内存 |
| **本地离线翻译** | 托管 `llama-server`（主力） / `candle` MarianMT（备选） | `candle-transformers`（版本未验证） + `reqwest` | **中** | 子进程按需启停；Linux 双显卡通过注入 `VK_DRIVER_FILES` 定向使用独显 |
| **基础组件** | 密钥环/配置/检测/自启/TTS | `keyring@4.2.0` / `lingua@1.8.0` / `auto-launch@0.6.0` | **低** | `lingua` 仅加载目标语种控制内存；`reqwest` 启用 `rustls` 纯 Rust TLS |

### 2. 最大的 3 个技术风险及规避/兜底策略

1. **风险一：Wayland 协议安全模型对“多显示器全屏冻结覆盖”与“窗口强置顶”的硬性限制（高风险）**
   * **成因**：标准 Wayland（非 `wlr-layer-shell` 协议，GNOME Mutter 不支持 `layer-shell`）禁止客户端自行定位窗口到指定显示器或声明 `AlwaysOnTop`，且 `ashpd` 返回的是多屏合成拼图，异构缩放显示器下易出现覆盖窗错位或只覆盖单屏。
   * **规避与兜底策略**：放弃“跨全屏单一大窗口”思路，改为**按显示器拆分或单窗口交互模式**：① 通过 `ashpd` 获取拼图后，读取显示器拓扑逻辑尺寸裁剪出当前鼠标所在屏（或弹出独立非全屏悬浮取景框）；② 若无法强置顶，在激活截图选区窗口时主动调用窗口激活请求，一旦监听到 `Unfocused`（用户切走）立即自动收起悬浮译文窗，避免窗口被遮挡后“假死”在后台。

2. **风险二：`iced 0.14` 缺乏原生只读文本划选组件，自研 `cosmic-text` 选区易引发交互与 DPI 缺陷（高风险）**
   * **成因**：原位截图翻译的核心高频操作是“鼠标划选部分译文复制”，`iced` 内置 `Text` 无法选中，基于 `cosmic-text` 从零实现选区渲染、鼠标命中测试、三击选段与剪贴板同步的维护成本极高。
   * **规避与兜底策略**：**架构层优先切换 GUI 框架至 `Slint 1.19.1`（Software Renderer）**，直接复用其只读 `TextInput` 的原生鼠标划选与系统剪贴板联动能力；若坚持使用 `iced`，则在译文气泡上提供“整段一键复制”按钮作为主交互，划选复制退化为点击气泡后弹出内置 `TextEditor` 只读编辑框进行复制。

3. **风险三：Wayland 剪贴板所有权生命周期与原生 AppID 缺失导致 Portal 重复弹窗（中/高风险）**
   * **成因**：① Wayland 下剪贴板数据由源进程实时提供，若截图/翻译浮窗销毁或使用不支持 `wayland-data-control` 的库，复制的图片/文本会立即失效；② 非 Flatpak 环境下，若进程未正确绑定 `.desktop` 文件 ID，`ashpd` 的 `Screenshot` 权限无法持久化，导致每次截图都弹系统授权框。
   * **规避与兜底策略**：① 剪贴板统一使用 `arboard@3.7.0` 并强制开启 `wayland-data-control` 特性，由后台常驻守护进程持有 `Clipboard` 实例而非临时浮窗；② 安装包/安装脚本在 Linux 下标准部署 `/usr/share/applications/scano.desktop`（或 `~/.local/share/applications/`）并在启动时设置匹配的 `prgname` / AppID，确保 Portal 权限一次授权永久静默。