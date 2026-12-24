# Scano 系统架构与工程维护指南

> 本文档描述 Scano 当前（`v1.1.1+` 架构审计精简版）的真实代码架构、模块职责、跨平台约束与核心数据流，替代早期立项草案。

---

## 1. 技术栈与核心约束

| 维度 | 当前实现 | 关键工程约束 |
| :--- | :--- | :--- |
| **语言与构建** | Rust 2024 Workspace（`scano-win` 为 edition 2021） | `scano-app` / `scano-platform` / `scano-core` / `scano-ocr` / `scano-translate` / `scano-cloud-auth` 全部 `#![forbid(unsafe_code)]`；Win32 FFI 隔离在 `scano-win` |
| **GUI 与渲染** | **`iced 0.14`**（`wgpu` + `tiny-skia` 回退 + `web-colors`） | `patches/iced_wgpu` 强制优先 8-bit Alpha（`Bgra8Unorm/Rgba8Unorm`）避免 Wayland sRGB 预乘白缝与 `Rgb10a2Unorm` 阴影归零，并移植 Evan Wallace 解析高斯圆角阴影；Linux 桌面入口锁 Intel 集显 + `WGPU_POWER_PREF=low` |
| **文本排版与光栅化** | **`cosmic-text 0.15`**（全工作区唯一版本，与 `iced 0.14` 共享） | `scano-core` 统一导出 `cosmic_text`；按需加载 `FontSystem`/`SwashCache`，空闲 60s 自动卸载 |
| **异步运行时** | 单一 `iced` Tokio 运行时 | 启动前用短命 `current_thread` 运行时完成单实例 IPC 检查与绑定后立即销毁；IPC 监听、托盘、预热全部运行在 `iced` 的 Tokio 运行时上 |
| **截屏与框选** | Linux：`ashpd` Portal（`modal=false` + 6s 超时 + 主动 `close()`）/ X11 `x11rb` + 独立 `_select` 子进程（`winit` + `softbuffer`）<br>Windows：单 HWND 原生 Win32/DXGI host（`scano-win/src/overlay_host.rs`） | Linux 通过 `MutterAnimGuard` 临时屏蔽 GNOME 开关窗动画；`capturing_since` 10s 状态自愈 |
| **本地 OCR** | **`PP-OCRv6 Small`** + 独立 DET(`max_side_len=1920`)/REC + 纯 Rust GPU-ArgMax（`onnx_opt.rs`）+ 固定阶梯分桶 + 并行 `PP-DocLayout-M` | Linux 通过独立子进程 `scano _ocr_worker` 隔离至独显 WebGPU/Vulkan（空闲 10 分钟退出释放显存）；Windows 走 DirectML；支持长图首段优先流式渲染 |
| **在线翻译 / 词典 / TTS** | 火山、必应、Google、有道截图一体化、有道网页、B站、微软、Yandex、DeepL、OpenAI 兼容 LLM、有道智云、百度、腾讯云、阿里云；剑桥/有道/离线 ECDICT SQLite；Edge Neural WebSocket TTS + Bing/系统回落 | 所有 HTTP 客户端统一经 `scano_cloud_auth::apply_proxy` 走三档代理（系统/直连/自定义）；Linux GNOME `gsettings` 代理探测带 10s TTL 缓存并在切换代理时失效；在线自由源支持并发竞速与 512 条内存缓存 |
| **配置与安全** | TOML (`~/.config/scano/config.toml` / `%APPDATA%\Scano\config.toml`) + `keyring` | API Key 仅存系统密钥环；`TranslateProviderKind` 保留已下线枚举位（`TransmartFree`/`IcibaFree`/`LocalLlama`/`LocalNmt`）兼容旧配置反序列化，启动时自动清洗 |

---

## 2. Cargo Workspace 目录与依赖拓扑

```text
├── Cargo.toml                         # Workspace root（release opt-level="s", OCR/图像热路径 opt-level=3）
├── patches/                           # 3 处定点上游补丁（iced_winit / iced_wgpu / ort WebGPU V2）
└── crates/
    ├── scano-core/                    # 纯逻辑零网络/GUI 依赖：config、model、history、lang、ipc、layout(聚类/擦除/光栅化/划选)
    ├── scano-translate/auth/          # `scano-cloud-auth`：公共云端签名（有道 v3 / 腾讯 TC3 / 百度 OAuth）、hex_encode、apply_proxy
    ├── scano-platform/                # OS 集成：capture、ipc(单实例锁)、hotkeys、tray(带图标缓存)、clipboard、secrets、tts、autostart、gnome_anim
    ├── scano-ocr/                     # 有道免 Key / 云端 OCR + 本地 PP-OCRv6/DocLayout/GPU-ArgMax (`local.rs`, `onnx_opt.rs`, `worker.rs`)
    ├── scano-translate/               # 多源翻译（`translate_concurrent` 并发框架）、词典（剑桥/有道/ECDICT）、Edge Neural TTS、音频拉取与代理校验
    ├── scano-win/                     # 隔离全部 Win32 unsafe：DXGI 截屏、单 HWND 选区/覆盖 host、颜色/几何工具
    └── scano-app/                     # 二进制入口 `scano`：CLI 分发、主状态机 (`main.rs`)、流水线 (`pipeline.rs`)、1+1 弹窗 (`popup.rs`)、原位覆盖 (`overlay.rs`)、贴图 (`pin.rs`)、设置 (`settings.rs`)、OCR 弹窗 (`ocr_popup.rs`)、主题与共享组件 (`theme.rs`, `icons.rs`)、Linux 框选器 (`selector.rs`)
```

**无环依赖方向**：
- `scano-core` ← 无内部依赖
- `scano-cloud-auth` ← `scano-core`
- `scano-win` ← 无内部依赖（仅 Windows 编译平台代码）
- `scano-platform` ← `scano-core`（Windows 下另依赖 `scano-win`）
- `scano-ocr` ← `scano-core`, `scano-cloud-auth`
- `scano-translate` ← `scano-core`, `scano-cloud-auth`
- `scano-app` ← `scano-core`, `scano-platform`, `scano-ocr`, `scano-translate`（Windows 下另依赖 `scano-win`）

---

## 3. 核心业务数据流

### 3.1 截图翻译与流式渲染
1. **触发**：热键 / 托盘 / CLI (`scano capture`) → 单实例 IPC → `Msg::Command(CaptureTranslate)`；立即异步预热本地 OCR (`prewarm_local_ocr_async`)。
2. **截屏与框选**：
   - Linux：`ashpd`/`x11rb` 截屏 → `MutterAnimGuard` → `_select` 子进程框选并保持遮罩 → 打开全屏 `Pane` 覆盖层后释放遮罩。
   - Windows：DXGI 截屏 → 单 HWND `WinOverlayHost` 内完成框选与加载提示。
3. **识别、排版与翻译 (`pipeline::process_stream`)**：
   - 长图本地 OCR 优先输出顶部 1–2 段 `StreamEvent::Partial` 立即翻译并光栅化展示，同时写入 512 条译文缓存；
   - 完整帧到达后：`PP-DocLayout-M` 分级信任（叶节点 `score >= 0.55` 且无内部栏缝）+ `layout.rs` 几何聚类兜底 → `analyze_and_inpaint` 背景擦除与前景对比度计算 → 并发/竞速翻译（复用首批缓存）→ `layout_and_rasterize` 排版光栅化与 `CharHitBox` 生成。
4. **交互与贴图**：原/译文统一经 `scano_core::layout::{hit_test_boxes, hit_test_nearest_by, selected_ranges_by, slice_selected_by}` 支持跨段划选复制；一键转为独立贴图窗（`pin.rs`），支持滚轮缩放、自定义阴影色/圆角、热切换翻译源与另存 PNG。

### 3.2 文本翻译与词典 (`popup.rs`)
- 极简 1+1 双栏（左侧输入 + 右侧译文/词典），统一系统默认无衬线字体与单表 19 语种映射（`LANG_SPECS`）。
- 防抖 350ms 后通过独立 `translation_seq` / `dictionary_seq` 防止旧响应覆盖新输入；切换翻译源仅失效翻译序列、保留进行中的词典查询。
- 朗读优先级：词典原生音频 (`fetch_audio_bytes`) → Edge Neural WebSocket TTS → Bing 网页 TTS → 系统 TTS；所有窗口关闭路径均经 `on_window_removed` 统一停止朗读并持久化窗口尺寸。

---

## 4. 关键测试与验证命令

- 全工作区单元测试：`cargo test --workspace`
- 发布构建：`cargo build --release --bin scano`
- 本机 Linux 原子部署：`cp target/release/scano ~/Applications/Scano/scano.new && mv -f ~/Applications/Scano/scano.new ~/Applications/Scano/scano`
