# Scano 架构设计与分阶段实施计划（T5）

> 基于 `docs/requirements.md` 与 `docs/research/T1-T4` 验收结果定型。本文档是所有实现任务（含 Codex 子代理派单）的唯一架构契约。

---

## 1. 技术栈终版锁定

| 维度 | 最终选型 | 关键说明 |
| :--- | :--- | :--- |
| **语言与构建** | Rust 2024 / Cargo Workspace (`rustc 1.100+`) | 严格零 `unsafe`（除必要平台 FFI 隔离模块） |
| **GUI 框架** | **`iced 0.14`** (`iced::daemon` + `tiny-skia` 软件渲染，禁用 `wgpu`) | 纯 Rust、MIT 协议、无窗口常驻 < 30MB、不唤醒 NVIDIA 独显 |
| **文本排版与原位划选** | **`cosmic-text`** + **`swash`** | 复用 T4 排版产出的 `CharHitBox` 在 `iced` 画布上实现原位鼠标划选高亮与 `Ctrl+C` 复制；浮窗划选用只读 `TextEditor` |
| **截屏** | Linux Wayland: **`ashpd`** (`Screenshot`, `interactive=false`)<br>Linux X11 / Windows 11: **`xcap`** | Linux 需部署 `scano.desktop` 绑定 AppID 以持久化 Portal 静默权限 |
| **全局触发** | Linux: **UDS 单实例 CLI** (`scano capture` / `ocr` / `translate`) + `ashpd GlobalShortcuts`<br>Windows: **`global-hotkey`** | UDS 监听 `$XDG_RUNTIME_DIR/scano.sock`，零延迟唤醒常驻进程 |
| **系统托盘** | Linux: **`ksni`** (StatusNotifierItem)<br>Windows: **`tray-icon`** | Linux 剥离 GTK3 依赖；无 AppIndicator 扩展时静默降级不 panic |
| **剪贴板** | **`arboard`** (Linux 启用 `wayland-data-control`) | 由后台常驻进程统一持有 `Clipboard` 实例，窗口关闭后数据不丢失 |
| **在线默认源** | OCR/一体化：**有道免 Key (`ocrtran.youdao.com/ocr/imgtranocr`)**<br>文本翻译：**Google `gtx`（代理）/ 必应 `ttranslatev3`（直连）**<br>词典：**有道 `dict.youdao.com/jsonapi`** | 均内置失败按序回落（Fallback Chain） |
| **本地离线源** | OCR：**`oar-ocr` + `ort`** (`load-dynamic` 按需下载)<br>翻译：**托管 `llama-server`**（Linux 双显卡注入 `VK_DRIVER_FILES` 定向跑 GTX 1650，空闲释放）+ 可选 `candle` MarianMT | 安装包不含模型，推理完空闲 60s 自动卸载释放内存 |
| **配置与安全** | **`serde` + `toml`** (`~/.config/scano/config.toml` / `%APPDATA%\Scano\config.toml`) + **`keyring`** | API Key 存系统密钥环，支持导入/导出（可选是否含 Key） |
| **语种检测 / TTS / 自启** | `lingua`（仅加载常用 8 语种）/ `tts` + 在线发音 / `auto-launch` | 开机自启默认关闭 |

---

## 2. Cargo Workspace 目录与依赖拓扑

```text
/home/air/项目/原位截图翻译/
├── Cargo.toml                     # Workspace root（统一 workspace.dependencies）
├── crates/
│   ├── scano-core/                # 纯逻辑、零 GUI/网络依赖：模型定义、TOML 配置、原位排版算法 (T4)
│   ├── scano-platform/            # OS 抽象：截屏 (Wayland/X11/Win)、UDS 单实例 IPC、快捷键、托盘、剪贴板、密钥环
│   ├── scano-ocr/                 # OCR 引擎 trait：有道免 Key OCR/一体化、官方 OCR API、本地 oar-ocr (Phase 3)
│   ├── scano-translate/           # 翻译与词典 trait：多 Profile 管理、Fallback 调度、Google/Bing/Youdao/OpenAI/DeepL/本地 LLM
│   └── scano-app/                 # 二进制入口 `scano`：CLI 分发 + iced 0.14 Daemon + 全屏原位窗 + 贴图窗 + 浮窗 + 设置窗
└── docs/
    ├── requirements.md
    ├── architecture.md            # 本文档 (T5)
    ├── tasks/
    └── research/
```

**依赖方向（严禁循环依赖）**：
- `scano-core` ← 无内部依赖
- `scano-platform` ← `scano-core`
- `scano-ocr` ← `scano-core`
- `scano-translate` ← `scano-core`
- `scano-app` ← `scano-core`, `scano-platform`, `scano-ocr`, `scano-translate`

---

## 3. 核心数据契约（`scano-core`）

1. **配置模型 (`AppConfig`)**：
   - `general`：开机自启（默认 `false`）、语言方向规则（默认智能中英互译）、历史上限 `N`（默认 `200`）。
   - `hotkeys`：三组独立快捷键（`capture_translate` / `capture_ocr` / `text_popup`）。
   - `ocr_profiles: Vec<OcrProfile>` + `default_ocr_id`（按序回落）。
   - `translate_profiles: Vec<TranslateProfile>` + `screenshot_default_id` + `popup_enabled_ids: Vec<String>`（截图单源、浮窗多源并排；同一厂商可建多份独立配置）。
   - `SecretStore` trait：默认对接系统 `keyring`，单测用内存 mock。
2. **原位排版模型（按 T4 第 5 节落地）**：
   - `OcrLine`（`bbox: RectF`, `text`, `confidence`）
   - `ParagraphBlock`（`id`, `source_bbox`, `render_bbox`, `source_lines`, `source_text`, `translated_text`, `style: ParagraphStyle`, `glyph_hitboxes: Vec<CharHitBox>`）
   - `TranslationOverlaySession`（`original_image`, `inpainted_image`, `rendered_image`, `view_mode`, `paragraphs`, `selection`）
   - 纯函数管线：`cluster_lines_to_paragraphs` → `analyze_and_inpaint` → `layout_and_rasterize`（单测可零 GUI 验证，目标 CPU < 50ms）。
3. **单实例 IPC 协议 (`IpcCommand`)**：
   - `CaptureTranslate` | `CaptureOcr` | `ToggleTextPopup` | `OpenSettings` | `Quit`

---

## 4. 分阶段实施路线与验收标准

### Phase 1：原位截图翻译核心闭环 MVP（当前优先）
目标：**在 Fedora 45 GNOME Wayland 上跑通从触发命令到原位覆盖、对比原文、划选复制、多张钉屏贴图的完整体验**。
- **P1.1 Workspace 骨架 + `scano-core`**：
  - 建立 5 个 crate 的 Cargo Workspace；
  - 实现 `AppConfig`（TOML 读写 + 默认免 Key 预置配置 + 导入导出）；
  - 实现 T4 原位排版核心（段落聚类、外环纯色/双线性背景擦除、Otsu 前景色 + WCAG 对比度兜底、`cosmic-text` 二分字号适配、`swash` 光栅化与 `CharHitBox` 生成）+ 完整单元测试。
- **P1.2 `scano-ocr` & `scano-translate`（MVP 引擎）**：
  - 实现有道免 Key 图片翻译/OCR 客户端（按 T1 实测协议：`ocrtran.youdao.com/ocr/imgtranocr`，支持既返回 `resRegions` 行坐标用于本地排版，也支持一体化直出模式）；
  - 实现 Google `gtx` + 必应 `ttranslatev3` + OpenAI 兼容 LLM 客户端 + 带顺序回落的调度器；
  - 补跑本机免 Key 接口连通性测试（验证直连/代理状态）。
- **P1.3 `scano-platform`（Linux Wayland/X11 + Windows 抽象）**：
  - `ashpd` Wayland 截屏 + `xcap` X11/Windows 截屏；
  - UDS 单实例 IPC（`scano capture` / `scano ocr` / `scano translate` / `scano settings`）；
  - `ksni` 托盘（无扩展时静默降级不 panic）+ `arboard` (`wayland-data-control`) 常驻剪贴板 + `keyring` 封装。
- **P1.4 `scano-app`（`iced 0.14` Daemon + 全屏原位窗 + 贴图窗）**：
  - `iced::daemon` 后台常驻（无窗口内存 < 30MB）；
  - 全屏冻结截图框选窗（首帧防白闪、右键松开取消防穿透）；
  - 选区原位译文覆盖层：**按住/切换 `Space` 对比原文**、**鼠标基于 `CharHitBox` 划选复制译文**、一键复制全部原文/译文、工具栏热切换翻译源重翻；
  - **多张独立钉屏贴图窗（Pin）**：完整保留对比原文 + 划选复制 + 拖动缩放 + 复制/另存图片；
  - 截图取字模式（`scano ocr`：只 OCR 不翻译，直接进剪贴板）。
- **Phase 1 验收门槛**：`cargo test --workspace` 全绿；Fedora GNOME Wayland 下执行 `scano capture` 能完成框选→原位译文→对比原文→划选复制→钉出 2 张贴图，且关闭所有窗口后常驻 RSS < 30MB。

### Phase 2：轻量文本翻译浮窗 + 词典 + 历史 + TTS
- 快捷键/CLI 唤出轻量浮窗（失焦自动隐藏，点钉常开并记忆位置大小）；
- 智能中英互译（`lingua` 检测中文→英，其余→中，支持临时覆盖）；
- 多源并排卡片并发请求（先回先显、可折叠、失败回落提示）；
- 单词/短语自动切词典视图（有道 `jsonapi` 音标/释义/例句/发音 + 必应/剑桥回落）；
- 浮窗翻译历史（最近 N 条本地存储、搜索、一键清空）；
- 原位层一键「送入浮窗多源对比」；系统 TTS + 有道/Edge TTS 朗读。

### Phase 3：设置界面 + 多 Profile 管理 + 官方 API
- 独立设置窗分页：常规 / 快捷键 / 翻译源（多配置增删改、拖拽排序、连通性测试）/ OCR / 离线模型 / 历史 / 关于；
- 展示配置文件路径并支持一键打开、导入/导出（可选是否含 Key）；
- 补齐官方 API：DeepL、有道智云、百度、腾讯云、阿里云；
- 开机自启开关（默认关）+ `ashpd GlobalShortcuts` / Windows `global-hotkey`。

### Phase 4：离线 OCR + 离线翻译双引擎
- 集成 `oar-ocr` + `ort` (`load-dynamic`) 按需下载模型与运行时，在线 OCR 失败/断网时静默切换并提示，空闲 60s 自动卸载释放内存；
- 集成 `llama-server` 按需子进程托管（Linux 双显卡注入 `VK_DRIVER_FILES` 定向跑 GTX 1650，空闲自动退出）与 Ollama 直连；
- 可选轻量 CPU NMT（`candle` MarianMT）。

### Phase 5：双平台打磨与交付
- Linux 部署脚本（安装至 `~/Applications/Scano/` + `~/.local/share/applications/scano.desktop` 绑定 AppID）；
- Windows 11 交叉/本地构建验证（DXGI 截屏、置顶原坐标贴图、`tray-icon`、`global-hotkey`）；
- 内存与耗时压测调优。

---

## 5. Codex 子代理执行规范
- 派单命令：`/usr/lib/chatgpt/resources/codex exec -m gpt-6.3-astra -c model_reasoning_effort=low -c approval_policy="never" -s workspace-write -C /home/air/项目/原位截图翻译 --skip-git-repo-check "<任务书>"`
- 每个任务限定改动范围与明确验收命令（`cargo check` / `cargo test`），完成后由总控验收 diff 与测试输出再进下一单。
