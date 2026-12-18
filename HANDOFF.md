# Scano Handoff 文档

> 工作区：`/home/air/项目/原位截图翻译`  
> 当前分支 / 提交：`main`（已建 GitHub 远端 `origin/main`）  
> 已部署二进制：`/home/air/Applications/Scano/scano`（`30MB`，`opt-level="s"` + `lto="thin"` + `strip=true`）  
> 桌面入口：`/home/air/.local/share/applications/scano.desktop`（含 Intel 集显 Vulkan 锁定，图标 `Icon=scano` → `~/.local/share/icons/hicolor/scalable/apps/scano.svg`）  
> 架构与需求基准：`docs/requirements.md`、`docs/architecture.md`、`docs/research/T1-glance.md` ~ `T4-layout.md`

---

## 1. 下个会话可选目标

- **Linux 端已彻底解决黑屏与缩小动画**（`c2e7120`，实测通过）：借鉴 `Netflate/LumineCapture`，通过 `org.gnome.Mutter.ScreenCast` 的 `disable-animations` 会话在截图/框选/钉屏/关闭期间临时关闭 Mutter 动画（不改 `gsettings`、无录屏红点），关窗后延迟 90ms 释放；`_select` 交接等待缩至 120ms。
- **Windows 端已切换原生 Win32/DXGI 架构**（`c2e7120`）：借鉴 `just4pepsi/RustPin` 新增 `crates/scano-win`（`DXGI + GDI` 自动回退抓屏 + 进程内 `CreateDIBSection` 脏区 `BitBlt` 框选 + 90ms 缓出淡入 + `DWMWA_TRANSITIONS_FORCEDISABLED` + `SW_HIDE` 关窗），`iced_winit` 关窗前补 cloak+hide。

### 下一阶段核心方向（UX 全面重构）
- **视觉质感参考**：`https://stringers.io/styles/`（`komako-workshop/stringers`，300+ 精致现代 App 风格，克制、有触感、去「AI 味」）的配色/留白/层次/质感，转译为桌面端设计系统；
- **界面排布对标大厂商业翻译客户端：金山词霸 / 网易有道翻译 / DeepL**（绝不走「开源工具能用就行」路线）：
  - 主界面以 **DeepL / 有道翻译** 式左右双栏翻译对照为核心（打开即用，而非直接弹出 7 个工程配置页）。
  - **开箱即用零配置**：把 Provider ID、TOML 导入导出、模型目录、回落顺序、命令行/Portal 等工程项全部隐藏到次级「设置 / 高级」中。
  - **钉屏（Pin）与翻译结果功能栏重构**（并入本次 UX）：先拆解学习 `LumineCapture` / `RustPin` / `SnowShot` / `Snipaste` / `PixPin` 的成熟功能栏方案（如：默认极简悬停浮现或纯贴图无常驻宽文字条、高识别度图标化 + Tooltip、右键菜单承接低频操作、不撑宽小图），绝不自造简陋长文字栏。
  - **截图翻译 / 截图识字 / 划词文本翻译 / 历史收藏** 一体化入口直达；快捷键采用按键录制（顺手补全 `Numpad0..=Numpad9`）。
- 其他待办：
  - 给 `.github/workflows/release.yml` 补 `Swatinem/rust-cache`，将 CI 从 ~25 分钟压到 ~5 分钟。
  - 清理 `extra.rs` 中 4 个失效的免 Key 源或按真实响应逐一修复。

---

## 2. 已完成状态（`cargo test --offline --workspace` 86/86 全绿）

| 模块 | 最新状态 | 关键文件 |
| :--- | :--- | :--- |
| **Git & CI** | 已初始化并关联 GitHub 远端；新增双平台 GitHub Actions（`windows-latest` MSVC + `ubuntu-latest`）。 | `.github/workflows/release.yml` |
| **Windows 11 支持** | 补齐 Windows 单实例 IPC（`127.0.0.1` + `%LOCALAPPDATA%\Scano\scano.ipc` 令牌）、`tray-icon 0.20` 托盘、`windows_subsystem = "windows"` 隐藏黑框。 | `scano-platform/src/{ipc,tray}.rs`, `scano-app/src/main.rs` |
| **离线双引擎** | 本地 OCR（`oar-ocr 0.11.2` + `ort 2.0.0-rc.15` `load-dynamic`，按需下载/清理，空闲 180s 卸载，4 物理线程 + CUDA provider 自动探测）；本地翻译（Ollama 直连 + 托管 `llama-server` 仅子进程注入 `VK_DRIVER_FILES` 独显 + 空闲 180s 退出 + `LocalNmt`）。<br>*注：实测本机无 CUDA/cuDNN，纯 CPU 跑 22 行本地 OCR 约 `3.4s`，远慢于有道云端一体化 `1.4s`，故本地 OCR 仅作断网兜底。* | `scano-ocr/src/local.rs`, `scano-translate/src/local.rs` |
| **翻译源与速度** | 接入 **哔哩哔哩翻译 (`BilibiliFree`)**（`Index-Translate` 免费公网 API，20s 超时、纯文本并发、清洗 `<think>`，实测可用且质量极佳）；默认截图走 **有道一体化 (`youdao`)**（JPEG Q78 最长边 `1280px` 上传，直接复用 `resRegions` 译文，实测 **`ocr=1372ms + translate=0ms + render=31ms = 1405ms`**）。<br>*注：`MicrosoftFree`/`TransmartFree`/`IcibaFree`/`YandexFree` 代码在 `extra.rs` 中但实测不可用，已从设置页「一键添加热门源」中移除（仅保留哔哩哔哩/必应/Google）。`YoudaoFree` 仅截图一体化有效，设置页已标注并修复「连通测试」提示。* | `scano-translate/src/{extra,bing,lib,cloud}.rs`, `scano-app/src/pipeline.rs` |
| **原位排版** | 修复列表误合并（优先复用有道 `resRegions`、补 `【` 前缀/左侧圆点像素检测/短尾行断段/段间距突变）、修复左对齐误判居中、修正 `orig_font_size` 为 `median_h * 0.68`、全段落（含单行）同级字号归一化、多行上限 `1.30×`、多行顶对齐平齐圆点 `•`。 | `scano-core/src/{layout.rs,layout/render.rs}` |
| **120fps 框选** | 新增独立轻量 `winit 0.30 + softbuffer 0.4` 子进程（`scano _select <rgba> <w> <h>`），经 `/dev/shm` 传输，使用 `present_with_damage` + `buffer.age()` 多缓冲脏矩形并集，**框选已完全不卡**，退出即 0 字节残留。 | `scano-app/src/selector.rs`, `scano-app/src/main.rs` |
| **现代 UI 与渲染** | 启用 `iced 0.14` **`wgpu` 硬件加速**（保留 `tiny-skia` 自动回退，`scano.desktop` 锁定 Intel UHD 610 集显 `intel_hasvk_icd.x86_64.json:intel_icd.x86_64.json` + `WGPU_POWER_PREFERENCE=low`，不唤醒 NVIDIA 独显）；自动调用 `fc-match :lang=zh-cn`（`Noto Sans CJK SC`）统一默认字体；新建 `theme.rs` 扁平细边设计系统重构全部 4 大界面；修复 `tiny-skia` 阴影脏矩形、标题栏中文豆腐块（改为 `Scano Settings` / `Scano Translate` / `Scano`）、浮窗 Wayland 拖动 `Blur` 误关、浮窗 `text_editor` 滚动叠字（改由 `scrollable` 包裹）。 | `scano-app/src/{theme,settings,popup,overlay,pin,main}.rs` |
| **钉屏贴图窗** | 通过 `[patch.crates-io]` 修补 `iced_winit 0.14.1`（`patches/iced_winit/src/lib.rs`）处理 `winit` Wayland `request_inner_size` 同步返回的 `Some(new_size)`，解决缩放（含放大）不重建 `wgpu` surface 的问题；启用 `transparent: true` + `pin_theme()` 透明背景，宽图顶栏（高 `36px`）与贴图严格同宽无缝衔接，窄图（`<384px`）居中紧凑无灰边；新增 HiDPI `scale_factor` 换算与 `Sheet` 单份 `CatmullRom` 缩小缓存（`1:1` 整数缩放走 `Nearest`），实测放大缩小与清晰度正常。 | `scano-app/src/{pin,overlay,theme,main}.rs`, `patches/iced_winit/`, `Cargo.toml` |
| **桌面集成与图标** | `ksni` 托盘启用 `MENU_ON_ACTIVATE = true` + 自定义 24×24 `icon_pixmap`；新增 `assets/scano.svg`；设置页「快捷键」新增「授权 Wayland 截屏权限」按钮（已完成本机 `scano` AppID 永久静默授权）；修复 `scano ocr` 关窗漏删 `self.windows` 导致的死锁；2 线程 tokio + 60s 空闲卸载 `FontSystem` + LTO 瘦身。 | `scano-platform/src/tray.rs`, `assets/scano.svg` |

---

## 3. 已知约束与待办备忘

- **推送远端同步 Windows `.exe`**：提醒用户在终端执行 `git push`，触发 GitHub Actions 编译最新 `scano-windows-x64.exe`（并核查 Windows 构建是否全绿）。
- **本机双显卡与运行规则**：
  - Intel UHD 610（Coffee Lake，Vulkan ICD 为 `intel_hasvk_icd.x86_64.json`）+ NVIDIA GTX 1650（`nvidia_icd.x86_64.json`）。GUI 绝不唤醒独显；`llama-server` 子进程才定向注入独显 ICD。
  - 沙盒内断网，新增依赖前需由用户在终端运行 `cargo fetch`。
  - `#![forbid(unsafe_code)]` 在 `scano-app` / `scano-platform` 保持开启；Windows 原生 Win32 `unsafe` 全部隔离在独立 crate `crates/scano-win` 中。
  - 替换运行中的 `/home/air/Applications/Scano/scano` 必须原子写入 `.new` 再 `mv -f`。
- **用户当前配置**（`~/.config/scano/config.toml`）：`default_ocr_id = "youdao"`、`screenshot_default_id = "youdao"`、`popup_enabled_ids = ["bing", "bilibili"]`。
- **已安装技能**：用户已安装 `ui-ux-pro-max` 至 `~/.gemini/config/skills/ui-ux-pro-max/`；用户明确偏好**原生极简克制桌面风格（拒绝 AI 味花哨渐变/大阴影/满屏药丸徽章）**。
- **后续可选**：清理 `extra.rs` 中 4 个失效的免 Key 源或按真实响应逐一修复；按需在 `wgpu` 基础上为分页/展开补轻量过渡动效。
