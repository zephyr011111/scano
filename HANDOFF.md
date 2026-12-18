# Scano Handoff 文档

> **更新日期**：2026-12-18 23:06 (GMT+8)  
> **工作区**：`/home/air/项目/原位截图翻译`  
> **远端 / 分支**：`https://github.com/zephyr011111/scano.git` · `main`  
> **当前最新提交**：`3bd0382`（Linux 端 `cargo test --workspace` **90/90 全绿**，已原子部署至 `/home/air/Applications/Scano/scano` `30M`）  
> **设计规范**：根目录 `DESIGN.md`（来源 `https://stringers.io/styles/cards/ivory-tide.md`，**Ivory Tide**）  
> **桌面入口**：`~/.local/share/applications/scano.desktop`（`Exec=.../scano translate`，已锁定 Intel UHD 610 集显 ICD + `WGPU_POWER_PREFERENCE=low`，右键动作保留 `截图翻译 / 截图取字 / 文本翻译浮窗 / 设置`）  
> **当前状态**：老板确认 Linux 端已达到**可接受、可用**阶段。

---

## 1. 本阶段已完成改动（`c2e7120` → `3bd0382`）

| 提交 | 核心改动 | 关键文件 |
| :--- | :--- | :--- |
| `9c7f0e2` | 回滚 `121a1f2`（其 `transparent: true` 全屏关窗帧暴露了 GNOME Mutter 50/51 黑色 `background` actor）。 | `scano-app/src/main.rs`, `patches/iced_winit/` |
| `c2e7120` | **双端底层截图与动画彻底解决**（首次双端 CI 全绿 `50300255303`）：<br>• **Linux**（借鉴 `Netflate/LumineCapture`）：新增 `MutterAnimGuard`，调用 `org.gnome.Mutter.ScreenCast` 的 `disable-animations: true` 会话（不改 `gsettings`、无录屏红点、崩溃自动释放），关窗延迟 `90ms` 释放；`_select` 交接等待缩至 `120ms`。<br>• **Windows**（借鉴 `just4pepsi/RustPin`）：新增独立 crate `crates/scano-win`（隔离全部 Win32 `unsafe`），`DXGI`（含 HDR FP16 ACES 映射与 64 点黑帧检测）+ `GDI BitBlt` 自动回退抓屏（替换 `xcap`），进程内 `CreateDIBSection` 脏区 `BitBlt` 框选遮罩（`DWMWA_TRANSITIONS_FORCEDISABLED`、90ms 缓出淡入、`SW_HIDE`→`DestroyWindow`、零子进程/零临时文件）；`patches/iced_winit` 恢复 Windows 关窗前 cloak+hide。 | `scano-platform/src/gnome_anim.rs`, `crates/scano-win/`, `scano-app/src/main.rs`, `patches/iced_winit/` |
| `2990546` | 新增零依赖自绘 Lucide 风格矢量图标库（`iced::widget::canvas`，17→20 个图标，零 emoji，不引入 `resvg`）；快捷键录制补全 `Numpad0..=Numpad9`；`.github/workflows/release.yml` 加入 `Swatinem/rust-cache@v2`（CI 从 ~28min 降至 ~5min）。 | `scano-app/src/icons.rs`, `settings.rs`, `.github/workflows/release.yml` |
| `58000a7` | **严格按 `Ivory Tide`（`DESIGN.md`）全量重做 UI**：象牙白纸 `#FAF8F3` 通铺、暖炭墨 `#1F1E1B` / 译文灰 `#6B675F` / 极细暖线 `#E9E5DC`、本机衬线字体（Linux `Noto Serif CJK SC`，Windows `Georgia`）、底部状态渐变潮汐（粉蓝待命 / 陶红翻译与译文 / 暖沙历史与设置）、半透明白底三圆悬浮胶囊（居中唯一实心墨圆）、全仓 **4px 无轨隐形滚动条**；修复 `scano.desktop` 启动默认打开 `translate`。 | `DESIGN.md`, `scano-app/src/{theme,popup,ocr_popup,settings,pin,overlay}.rs` |
| `b22daab` | **无边框一体化顶栏 + 8 项体验修复**：主窗/设置窗/OCR 窗启用 `decorations: false` + Linux Wayland `transparent: true` + `14px` 圆角 `theme::window_frame`；Windows 11 `DWMWA_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND` 原生圆角；新增 `general.font_size` 4 档字号（`15/18/21/24`）；`AppConfig::default()` 内置全部 4 个免 Key 源（`youdao/bilibili/bing/google`）并移除「一键添加」区；补齐 `theme::menu` 下拉样式与 `8px` 统一圆角、免 Key 隐藏密钥框；重做主窗与设置页历史记录列表（`3px` 潮汐竖条 + 折行截断 + `1px` 细线）；双端托盘左键单击直接切换/唤出主翻译窗（Linux `MENU_ON_ACTIVATE = false`）。 | `scano-core/src/config.rs`, `scano-platform/src/tray.rs`, `scano-app/src/`, `patches/iced_winit/` |
| `6be3f5c` | **钉屏（Pin）PixPin 化**：悬停胶囊移至贴图**下方**（Linux Wayland 预留 `40px` 透明槽位无跳动，Windows 悬停向下展开），不遮挡文字；空白处/查看原文左键直接拖动（`Grab` 光标），译文文字上左键划选（`Text` 光标）；Linux Wayland 彻底隐藏无效的置顶按钮。 | `scano-app/src/{pin,overlay,main,popup}.rs` |
| `d758065` | 主窗/设置窗/OCR 窗补齐 3×3 镂空 8 向边缘/四角拉伸热区（`6px` 边 / `10px` 角，调用 `window::drag_resize` → Wayland `xdg_toplevel.resize` / Windows `handle_os_dragging`）。 | `scano-app/src/main.rs` |
| `4d167a1` | 独立 `46px` 纯净标题栏 + 共享 `34×34px` 统一图标按钮（`icons::bar_btn` / `window_controls`）；顶栏支持左键拖动、双击最大化、**右键唤出原生系统窗口菜单**（`window::show_system_menu`）；「自动检测 ⇄ 自动目标」独立成第二行 `42px` 语言栏并精确居中（50.0%）；三窗左右 `28px` 对称边距。 | `scano-app/src/{icons,main,popup,ocr_popup,settings}.rs` |
| `b53759f` | **1 + N 并排对照列 & 隐藏 `YoudaoFree`**：最左 1 列原文 + 右侧 N 列译文（查词时词典作为独立首列），全引擎统一 `32px` 栏头 + 细线 + 等大字号 `body_sz`；窄窗时左侧固定、右侧自动启用 4px 细横向滚动条；默认窗宽 `980×560`；文本翻译与设置页隐藏仅用于截图的 `YoudaoFree`（底层仍保留供截图一体化静默使用）。 | `scano-app/src/{popup,settings,theme}.rs` |
| `3bd0382` | **微软免费 Azure Neural 真人语音 + 停止/防叠音 + 潮汐淡出分割线 + 可拖分栏**：复用已预热必应会话调用 `https://cn.bing.com/tfettts`（国内直连免代理，支持 `XiaoxiaoNeural` / `JennyNeural` / `NanamiNeural` 等，长文本按句分段，Linux `ffplay`/`pw-play`，Windows 内置 `MediaPlayer`，断网回落本地 TTS）；播报中切 `■` 停止键，再点停播、切换先停旧再播新、关窗/退出自动停播；垂直分割线改用 `theme::v_divider_fade` 淡入底部潮汐；**仅原文与译文区之间**主分割线可拖动（双击重置等宽），译文列之间不可拖且严格等宽，缩放按比例自动分配。 | `scano-translate/src/bing.rs`, `scano-platform/src/tts.rs`, `scano-app/src/` |

---

## 2. 下个会话优先事项（待办）

1. **确认 Windows CI 绿灯并实机复测**：
   - 本次收尾已一并修复 `patches/iced_winit/src/lib.rs` 的 2 处 Windows 编译报错（`win32_set_dwm_i32` 缺 `#[allow(unsafe_code)]` 及 `settings` 变量名改为 `window.raw.is_resizable() && window.raw.fullscreen().is_none()`），并清理了 `popup.rs` 的 `SplitEnd` 死代码警告。
   - 下个会话只需确认最新 CI Run 绿灯（`gh run list --limit 3`），下载 `scano-windows-x64.exe` 验证 Windows 11：无边框圆角、8 向拉伸、右键系统菜单、托盘单击、Azure Neural `MediaPlayer` 播放与停止、钉屏悬停下方胶囊展开与拖动。
3. **可选打磨（按老板后续反馈）**：
   - 清理 `scano-translate/src/extra.rs` 中 4 个失效的免 Key 源（`MicrosoftFree`/`TransmartFree`/`IcibaFree`/`YandexFree`）。
   - 设置页支持挑选 Azure Neural 音色（如晓晓 / 云希 / 晓伊）与语速。
   - 若未来需要，给 `RustPin` 的 `LICENSE` 文件归档留证（目前仅在其 `Cargo.toml` 声明 `license = "MIT"`）。

---

## 3. 架构与环境关键约束

- **本机环境**：Fedora Linux 45 Workstation（`air@Air-Redmi-G`，GNOME 51 / Wayland，Intel UHD 610 + NVIDIA GTX 1650）。GUI 绝不唤醒独显；替换 `/home/air/Applications/Scano/scano` 必须原子写入 `.new` 再 `mv -f`。
- **`unsafe` 边界**：`scano-app` 与 `scano-platform` 保持 `#![forbid(unsafe_code)]`；Windows 原生 Win32 `unsafe` 全部隔离在 `crates/scano-win`（edition `2021`）。
- **GNOME Wayland 特性**：标准 `xdg_toplevel` 无置顶协议，老板已明确不需要 GNOME Shell 扩展，直接使用右键顶栏 →「总在最前」。
- **用户铁律**：凡是成熟开源已解决的问题（窗口动画/闪烁/拉伸/托盘/TTS/功能栏等），先查公认成熟开源项目真实源码（不轻信 README），禁止闭门造车叠补丁；问「为什么」≠ 授权动手改。
