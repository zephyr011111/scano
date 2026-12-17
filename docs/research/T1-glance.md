# Glance（v0.2.34）源码调研报告

**核心结论**：Glance（`https://github.com/Harukaon/Glance`）采用 **Tauri 2 + 原生 HTML/JS 主窗口 + `winit`/`softbuffer` 原生全屏选区窗口（Windows/Linux）** 的混合架构。其「原位截图翻译」**不在本地做任何图像擦除、背景取色或字号排版**，而是将框选区域编码为 PNG 后直接上传至有道智云免 Key 图片翻译接口（`https://ocrtran.youdao.com/ocr/imgtranocr`），由有道服务端完成 OCR、擦除与译文回填，并返回整张渲染后的 Base64 JPEG（`image` 字段）与带坐标的 `resRegions` 结构；客户端仅将服务端返回的 JPEG 解码为 RGBA 并覆盖回原选区。该设计开发成本极低，但存在**强依赖有道云端渲染、无法划选复制原位译文、无离线能力、Wayland 原生支持残缺**等结构性短板。

---

## 1. 整体架构

### 1.1 技术栈与目录结构

* **桌面框架**：Tauri 2.1.1（`src-tauri/Cargo.toml:25`），使用 `tauri-plugin-global-shortcut`、`tauri-plugin-autostart`、`tauri-plugin-single-instance`（`src-tauri/Cargo.toml:26-28`）。
* **后端（Rust 2021）**：`reqwest`（HTTP 客户端）、`screenshots` 0.8.10（Windows/Linux 截屏）、`winit` 0.30 + `softbuffer` 0.4（Windows/Linux 全屏选区与原位覆盖渲染）、`image` 0.25.5（PNG 编码 / JPEG 解码）、`arboard` 3（剪贴板）、`xcb` 1.3 + `display-info` 0.4（Linux X11/XRandR 几何与焦点控制）（`src-tauri/Cargo.toml:10-49`）。
* **前端（WebView）**：无任何前端框架，纯原生 HTML/CSS/ES Module（`ui/index.html`、`ui/app.js`、`ui/capture.html`、`ui/capture.js`、`ui/overlay.html`、`ui/styles.css`）。

核心模块职责如下：

| 模块路径 | 核心职责 |
|---|---|
| `src-tauri/src/main.rs` | 应用初始化、单实例保护、开机静默自启、系统托盘菜单、全局快捷键注册与 Tauri 命令挂载（`main.rs:86-248`） |
| `src-tauri/src/app_state.rs` | 全局状态 `SharedState`（配置、有道客户端、文本翻译器、截图会话 `ActiveCaptureSession`、主窗逻辑可见性 `main_window_shown`）（`app_state.rs:12-70`） |
| `src-tauri/src/commands.rs` | Tauri 命令入口、截图流程编排、原生事件循环桥接（`handle_capture_events`）、剪贴板与更新检查（`commands.rs:32-1569`） |
| `src-tauri/src/capture.rs` | 跨平台屏幕枚举、鼠标所在显示器定位与全屏/虚拟桌面截屏（`capture.rs:69-1181`） |
| `src-tauri/src/capture_window.rs` | 基于 `winit` + `softbuffer` 的常驻单例事件循环、无边框全屏遮罩窗、选区绘制、Loading 动画与原位结果覆盖（`capture_window.rs:55-1033`） |
| `src-tauri/src/api.rs` | 有道免 Key 图片翻译客户端（签名生成、Multipart 上传、响应解析）（`api.rs:16-224`） |
| `src-tauri/src/translate_engine.rs` | 文本翻译路由，分发至 Bing / 内置免 Key 引擎 / LLM（`translate_engine.rs:10-61`） |
| `src-tauri/src/config.rs` | `settings.json` 与 `history.json` 读写持久化（`config.rs:9-63`） |

### 1.2 从触发快捷键到渲染原位译文的完整调用链

```text
全局快捷键 (Ctrl+Shift+X)
  └─▶ commands::apply_hotkey (commands.rs:81-101)
       └─▶ commands::toggle_capture (commands.rs:541-551)
            └─▶ commands::begin_capture_with_mode (commands.rs:553-577)
                 └─▶ commands::begin_capture_impl (commands.rs:579-824)
                      ├─ 1. 隐藏主窗口 hide_main_window_before_capture (commands.rs:598)
                      ├─ 2. 截屏并存入 SharedState.capture_session:
                      │     ├─ [Windows] capture::find_cursor_monitor -> capture_screen_to_memory (commands.rs:707-723)
                      │     ├─ [Linux]   capture::find_cursor_monitor -> capture_virtual_desktop_to_memory (commands.rs:763-779)
                      │     └─ [macOS]   capture::find_cursor_monitor -> capture_screen_with_preview (commands.rs:605-625)
                      └─ 3. 打开全屏选区窗口:
                            ├─ [Win/Linux] capture_window::start_capture -> CaptureCommand::StartCapture
                            │              (commands.rs:748-750, 808-810; capture_window.rs:111-133)
                            └─ [macOS]     commands::create_capture_window (WebView 加载 capture.html) (commands.rs:691, 1406)

用户拖拽选区并松开左键
  ├─ [Win/Linux] capture_window::end_drag -> finish_selection -> 发送 CaptureEvent::Selection (capture_window.rs:756-766, 853-861)
  │    └─▶ commands::handle_capture_events (commands.rs:985-1108)
  │         ├─ 发送 CaptureCommand::ShowLoading 显示转圈动画 (commands.rs:1041)
  │         ├─ capture_window::crop_rgba + encode_cropped_png (commands.rs:1043-1058)
  │         ├─ commands::translate_capture_png -> YoudaoClient::translate_image_bytes (commands.rs:1060, 1233-1307; api.rs:28-70)
  │         ├─ decode_jpeg_to_rgba 将有道返回的 image(Base64 JPEG) 解码为 RGBA (commands.rs:1063-1070, 1392-1403)
  │         └─ 发送 CaptureCommand::ShowResult { rgba_bytes, x, y, w, h } (commands.rs:1072-1080)
  │              └─▶ capture_window::redraw_session 调用 blit_pixels 覆写选区缓冲并 present (capture_window.rs:646-681, 889-911)
  └─ [macOS] ui/capture.js pointerup -> submitSelection -> invoke("submit_capture_selection") (ui/capture.js:212-240, 312-330)
       └─▶ commands::submit_capture_selection -> translate_capture_png (commands.rs:864-983)
            └─▶ 返回 imageBase64 给 capture.js，赋值给 <img id="capture-selection-result"> (ui/capture.js:173-175, 232)
```

---

## 2. 有道免 Key 接口

### 2.1 接口端点（Endpoints）

Glance 代码库中涉及两个有道免 Key 接口：
1. **图片 OCR 翻译接口（核心）**：`POST https://ocrtran.youdao.com/ocr/imgtranocr`（`src-tauri/src/api.rs:61`）。
2. **有道词典文本查询接口（辅助模块）**：`GET https://dict.youdao.com/jsonapi_s`（`src-tauri/src/youdao_text_translate.rs:34`，当前未接入 `TextTranslator` 枚举路由，`main.rs:153` 与 `translate_engine.rs:38-59` 未使用该客户端）。

### 2.2 签名 / 加密算法与常量来源

图片翻译接口采用 **MD5 摘要签名**，无外部加密密钥，全部常量硬编码在源码中（源于有道桌面词典客户端参数）：

* **固定密钥常量**：`IMAGE_TRANSLATE_SECRET = "VPaHE3kX_vl4BhgYiu2n"`（`src-tauri/src/api.rs:16`）。
* **默认客户端标识**：`clientele = "deskdict"`（`src-tauri/src/models.rs:149`）。
* **随机盐值 `salt`**：由 UUIDv4 取模生成 `[0, 1)` 之间的浮点字符串，例如 `0.12345678901234567`（`src-tauri/src/api.rs:219-223`）。
* **签名计算步骤**（`src-tauri/src/api.rs:202-217`）：
  1. 将上传图片的原始二进制字节进行标准 Base64 编码，记为 `image_b64`。
  2. 拼接图片摘要串 `digest_source` = `image_b64[0..10]` + `str(len(image_b64))` + `image_b64[-10..]`（即 Base64 首 10 字符 + 总长度十进制字符串 + 末 10 字符）。
  3. 拼接签名原文：`raw = clientele + digest_source + salt + IMAGE_TRANSLATE_SECRET`。
  4. 计算小写 32 位十六进制 MD5：`sign = md5_hex(raw)`。

### 2.3 请求参数（`multipart/form-data`）

表单字段定义于 `src-tauri/src/api.rs:42-57`：

| 字段名 | 类型 | 示例 / 默认值 | 说明 |
|---|---|---|---|
| `multipartFile` | File | `capture.png` (`image/png`) | 裁剪后的选区图片字节 |
| `clientele` | Text | `deskdict` | 客户端标识（参与签名） |
| `salt` | Text | `0.482910...` | 随机浮点字符串（参与签名） |
| `sign` | Text | 32 位小写 hex | MD5 签名 |
| `from` | Text | `auto` / `en` / `zh-CHS` 等 | 源语言代码 |
| `to` | Text | `zh-CHS` / `en` 等 | 目标语言代码 |
| `isSaveHistory` | Text | `"true"` | 固定传 `"true"` |
| `isSyncSaveHistory` | Text | `"true"` | 固定传 `"true"` |
| `funDesc` | Text | `"photo_translate"` | 触发服务端原位图片渲染的关键功能标识 |

### 2.4 响应 JSON 结构与坐标布局字段

Glance 自身仅反序列化了 `errorCode`、`image`、`lanFrom`、`lanTo`、`requestId`、`resRegions`（含 `boundingBox`、`context`、`tranContent`、`color`、`lines[].text`）（`src-tauri/src/api.rs:73-116`）。通过本次本地实测，完整响应 JSON 含以下关键布局与渲染字段：

* **顶层字段**：
  * `errorCode`：`"0"` 表示成功。
  * `image`：Base64 编码的 **JPEG 图片**（已由服务端擦除原文并回填译文；**空白无字图片时该字段缺失**）。
  * `image_size`：`[height, width]`（高在前、宽在后）。
  * `lanFrom` / `lanTo`：识别到的源语言与目标语言。
  * `textAngle` / `orientation`：文本旋转角度与图片方向。
* **`resRegions[]`（段落/区域级布局，重点坐标字段）**：
  * `boundingBox`：原文区域矩形，格式 `"x,y,width,height"`（如 `"18,28,176,12"`，`api.rs:184-200` 按此解析）。
  * `verticesBoundingBox`：原文四角顶点坐标 `"x1,y1,x2,y2,x3,y3,x4,y4"`。
  * `transBoundingBox`：译文排版区域矩形 `"x,y,width,height"`。
  * `transVerticesBoundingBox`：译文四角顶点坐标。
  * `context`：OCR 识别的原文段落文本。
  * `tranContent`：翻译后的译文文本。
  * `color` / `colors`：文字颜色标记（常见 `"default"`）。
  * `lineheight`：行高像素值（如 `16`）。
  * `dir`：排版方向（`"h"` 横排）。
  * `lines[]`：按行拆分的结构，含 `text`、`boundingBox`、`verticesBoundingBox`、`textHeight`、`words[]`（逐词坐标与文本）。
  * `transLines[]`：按译文行拆分的结构，含 `content`、`boundingBox`、`verticesBoundingBox`、`words[]`（逐字坐标与文本）。

### 2.5 常见错误码与异常行为

* `errorCode == "0"`：请求成功。在 `src-tauri/src/api.rs:120-125` 中，Glance 仅判断 `self.error_code != "0"` 并统一抛出 `youdao errorCode={code}`，未做细分错误码映射（其他具体数字错误码在当前仓库源码中无记录，标为**未验证**）。
* **空白/无文字图片实测**：返回 `errorCode: "0"` 且 `resRegions: []`，同时**不返回 `image` 字段**。
* **签名错误实测**：当 `sign` 校验失败时，接口直接返回 **HTTP 500 Internal Server Error**（而非 JSON 错误码）。

### 2.6 可复现最小 Python 示例与实测结果

在本地环境构造 `360x80` 白底黑字图片（内容 `"Hello World! Quick screen translation."`）实际运行以下脚本验证通过：

```python
import base64, hashlib, io, json, urllib.request, uuid
from PIL import Image, ImageDraw

img = Image.new("RGB", (360, 80), color=(255, 255, 255))
ImageDraw.Draw(img).text((20, 28), "Hello World! Quick screen translation.", fill=(0, 0, 0))
buf = io.BytesIO()
img.save(buf, format="PNG")
png_bytes = buf.getvalue()

CLIENTELE, SECRET = "deskdict", "VPaHE3kX_vl4BhgYiu2n"
salt = str(int(uuid.uuid4().int % 10**18) / 10**18)
b64 = base64.b64encode(png_bytes).decode("ascii")
digest_source = f"{b64[:10]}{len(b64)}{b64[-10:]}"
sign = hashlib.md5(f"{CLIENTELE}{digest_source}{salt}{SECRET}".encode()).hexdigest()

boundary = "----GlanceBoundary" + uuid.uuid4().hex
parts = [
    f'--{boundary}\r\nContent-Disposition: form-data; name="multipartFile"; filename="capture.png"\r\nContent-Type: image/png\r\n\r\n'.encode()
    + png_bytes + b"\r\n"
]
for k, v in [("clientele", CLIENTELE), ("salt", salt), ("sign", sign),
             ("from", "auto"), ("to", "zh-CHS"), ("isSaveHistory", "true"),
             ("isSyncSaveHistory", "true"), ("funDesc", "photo_translate")]:
    parts.append(f'--{boundary}\r\nContent-Disposition: form-data; name="{k}"\r\n\r\n{v}\r\n'.encode())
parts.append(f"--{boundary}--\r\n".encode())

req = urllib.request.Request(
    "https://ocrtran.youdao.com/ocr/imgtranocr",
    data=b"".join(parts),
    headers={"Content-Type": f"multipart/form-data; boundary={boundary}"},
    method="POST",
)
with urllib.request.urlopen(req, timeout=15) as resp:
    data = json.loads(resp.read().decode("utf-8"))
    print("errorCode:", data["errorCode"], "lanFrom:", data["lanFrom"], "image_len:", len(data.get("image", "")))
    print(json.dumps(data["resRegions"], ensure_ascii=False, indent=2))
```

**实测输出摘要**（2026-12-14 本地终端实测通过）：
* 正常文本图：返回 HTTP 200，`errorCode: "0"`，`lanFrom: "en"`，`lanTo: "zh-CHS"`，`image` 长度 `12176` 字符（JPEG），`resRegions[0]` 含 `boundingBox: "18,28,176,12"`、`context: "Hello World! Quick screen translation."`、`tranContent: "你好，世界！快速屏幕翻译。"`、`lineheight: 16`、`transBoundingBox: "18,28,112,11"` 及逐词坐标 `lines` / `transLines`。
* 纯白无字图：返回 HTTP 200，`errorCode: "0"`，`resRegions: []`，无 `image` 字段。
* 篡改 `sign`：返回 HTTP 500 Internal Server Error。

---

## 3. 原位渲染实现

**结论**：Glance **没有任何客户端侧的原位图像合成/排版算法**。擦除、取背景色、字号计算、段落合并全部由有道服务端完成并返回成品 JPEG；客户端仅做整图解码与像素块拷贝。

* **原文擦除与背景取色**：未在客户端实现。`src-tauri/src/commands.rs:1060-1088` 直接获取有道返回的 `rendered_image_base64`（即服务端 `image` 字段），调用 `decode_jpeg_to_rgba`（`commands.rs:1392-1403`）解码为 RGBA 像素数组。
* **字号计算与多行/段落合并**：未在客户端实现。尽管 `src-tauri/src/api.rs:73-161` 解析了 `resRegions` 里的 `boundingBox`、`context`、`tranContent`、`color`、`lines`，但这些字段仅用于写入 `history.json`（`commands.rs:1294-1297`）或在「截图复制（`CopyText`）」模式下拼接 `region.source`（`commands.rs:1356-1361`），**从未参与任何渲染绘制**。
* **结果覆盖方式**：
  * **Windows / Linux**：`capture_window::redraw_session` 通过 `blit_pixels` 将解码后的译文像素直接覆写进 `softbuffer` 帧缓冲对应选区 `(res.x, res.y, res.w, res.h)`（`src-tauri/src/capture_window.rs:646-660`）。
  * **macOS**：`ui/capture.js:173-176` 直接在选区 `div` 内渲染 `<img id="capture-selection-result" src="data:image/jpeg;base64,...">`。
  * **独立浮层（保留未使用）**：`ui/app.js:987-1002` 的 `renderOverlay()` 同样只渲染单张 `<img>`，并按 `overlayOpacity`（默认 `0.92`）设置透明度。

---

## 4. 截屏与窗口机制

### 4.1 跨平台截屏与全屏覆盖窗实现

| 平台 | 截屏方案 | 选区覆盖窗方案 | 多显示器与 DPI 处理 |
|---|---|---|---|
| **Windows** | `screenshots::Screen::capture_area_ignore_area_check(0, 0, info.width, info.height)`（底层 BitBlt）（`src-tauri/src/capture.rs:658-672`） | `winit` + `softbuffer` 常驻单例事件循环线程，创建单屏 `Fullscreen::Borderless` 无边框置顶窗（`src-tauri/src/capture_window.rs:55-108, 327-336`） | **仅截鼠标所在单屏**（`find_cursor_monitor` 调 `GetCursorPos` + `Screen::from_point`），刻意放弃跨屏拖拽以规避混 DPI 黑屏（`src-tauri/src/commands.rs:698-706`） |
| **Linux (X11)** | **绕过 `screenshots`**，直接用 `xcb::randr::GetMonitors` 取物理几何 + `xcb::x::GetImage`（`ZPixmap`）抓取根窗口像素（`src-tauri/src/capture.rs:173-239, 483-588`） | `winit`（强制 `with_x11()`）+ `softbuffer` 创建覆盖虚拟桌面的无边框窗，设置 `with_override_redirect(true)` + `WindowType::Notification`，并用 `xcb::x::SetInputFocus` 抢占/归还键盘焦点（`capture_window.rs:72-88, 149-231, 357-363`） | 拼接所有显示器为单一 `VirtualDesktopCapture`（`capture.rs:695-754`），支持跨屏框选，通过 XRandR 修正 `display-info` 分数缩放误差（`capture.rs:159-172`） |
| **Linux (Wayland)** | 仅在 `linux_uses_x11()` 返回 `false` 时走 `screenshots::Screen::capture()`（`capture.rs:466-480, 625-638`）；`get_cursor_position()` 直接失败回退主屏（`capture.rs:71-84, 409-438`） | `winit` 未调用任何 Wayland Layer-Shell 协议，且 `capture_window.rs:357-363` 仍强行附带 X11 扩展属性；`with_position` 在 Wayland 下无效 | 实测不可用（见下文 Issues），属于残缺状态 |
| **macOS** | 调用系统 CLI `screencapture -x -D <ordinal> -t jpg` 写 `/private/tmp/` 后读取解码（`capture.rs:963-1034`） | Tauri `WebviewWindowBuilder` 加载 `capture.html`，通过 `objc2_app_kit` 将 `NSWindow` 层级设为 `NSMainMenuWindowLevel + 1` 并启用 `CanJoinAllSpaces`（`commands.rs:1406-1534`） | 仅截鼠标所在屏（`NSEvent::mouseLocation` + `CGDisplay::displays_with_point`）（`capture.rs:242-315`） |

### 4.2 GitHub Issues / PR 中的跨平台已知问题与修复方案

1. **Windows 混 DPI / 4K 黑屏**（[Issue #26](https://www.google.com/search?q=https://github.com/Harukaon/Glance/issues/26)、[PR #21](https://www.google.com/search?q=https://github.com/Harukaon/Glance/pull/21)）：
   * *现象*：3840×2160 高分屏或 100%+125% 混 DPI 多屏下，截图遮罩整屏黑屏。
   * *根因*：`screenshots::Screen::capture()` 对 `display-info` 物理宽高二次乘以 `scale_factor`，且跨屏超大 `softbuffer` HWND 在混 DPI 下会黑屏。
   * *修复*：改用 `capture_area_ignore_area_check`，且 Windows 退回单屏 `Fullscreen::Borderless`（`capture.rs:658-672`、`commands.rs:698-706`）。
2. **Windows 截图后转圈卡死**（[PR #3](https://github.com/Harukaon/Glance/pull/3)、[PR #32](https://www.google.com/search?q=https://github.com/Harukaon/Glance/pull/32)）：
   * *根因*：早期非 macOS 分支漏写 `capture_session` 导致报错被吞（PR #3）；空白区域截图有道不返回 `image` 时未发停止转圈指令（PR #32 新增 `HideLoading`）。
3. **Linux 无法使用 / Wayland 报错**（[Issue #24](https://www.google.com/search?q=https://github.com/Harukaon/Glance/issues/24)、[Issue #30](https://www.google.com/search?q=https://github.com/Harukaon/Glance/issues/30)）：
   * *现象*：Issue #24 报错 `Linux cursor position not available without x11`；Issue #30（Ubuntu 26.04.1 LTS 默认 Wayland）截屏翻译无法正常使用（open）。
   * *现状*：代码虽为 Issue #24 增加了回退主屏与 X11 `override_redirect` / `SetInputFocus` 修复，但 **Wayland 下既无法定位光标所在屏，也无法通过 `winit` 普通窗口实现全屏截屏遮罩与全局选区**。
4. **窗口交互与设置布局缺陷**（[Issue #23](https://github.com/Harukaon/Glance/issues/23)、[Issue #27](https://github.com/Harukaon/Glance/issues/27)、[PR #28](https://www.google.com/search?q=https://github.com/Harukaon/Glance/pull/28)、[PR #29](https://www.google.com/search?q=https://github.com/Harukaon/Glance/pull/29)）：
   * 切换设置或引擎会导致主窗口高度异常增高 2px；点击应用内「截图翻译」按钮时主窗口尚未完全隐藏就被截入画面。

---

## 5. 配置与翻译源

* **配置文件路径与格式**（`src-tauri/src/main.rs:100-103`、`src-tauri/src/config.rs:15-24`）：
  * 路径为 Tauri `app.path().app_data_dir()`（Windows：`%APPDATA%\com.harukaon.glance\`；Linux：`~/.local/share/com.harukaon.glance/`；macOS：`~/Library/Application Support/com.harukaon.glance/`），兜底 `./.glance/`。
  * 包含两个 JSON 文件：`settings.json`（`TranslatorSettings` 序列化）和 `history.json`（`Vec<TranslationHistoryItem>`，仅 `translate_capture_png` 写入截图翻译历史，文本翻译不写历史，`commands.rs:1294-1297`）。
* **当前支持的 OCR 与图片翻译源**：
  * **仅 1 个**：有道免 Key 图片翻译接口（`YoudaoClient`，`api.rs:61`），OCR（`CopyText` 模式）与原位翻译（`Translate` 模式）均共用此接口（`commands.rs:1309-1368`）。无其他 OCR 或图片翻译源。
* **当前支持的文本翻译源**（`src-tauri/src/models.rs:7-15`、`translate_engine.rs:38-59`、`builtin_translate.rs:1-385`）：
  * **Bing**（默认，抓取 `cn.bing.com`/`www.bing.com` token 后调 `/ttranslatev3`，`bing_translate.rs`）
  * **Google**（免 Key `translate.googleapis.com/translate_a/single?client=gtx`）
  * **Microsoft**（内置 Android App HMAC-SHA256 签名调 `api.cognitive.microsofttranslator.com`）
  * **Transmart**（腾讯交互翻译 `transmart.qq.com/api/imt`，硬编码 `client_key`）
  * **Yandex**（`translate.yandex.net/api/v1/tr.json/translate`）
  * **iCiba**（金山词霸 `dictionary.iciba.com/dictionary/fy/batch`，MD5 签名）
  * **LLM**（OpenAI 兼容 `/chat/completions`，`llm_translate.rs:41-137`）
  * 注：`youdao_text_translate.rs` 存在源码但未注册到 `TextTranslateEngine` 枚举中。

---

## 6. 缺陷清单（对照 Scano 需求）

| 评估维度 | Glance 现状与缺陷 | 源码依据 |
|---|---|---|
| **1. 多套 API Key 配置保存与切换、失败自动回落** | **完全缺失**。`LlmConfig` 仅支持单组 `baseUrl` + `apiKey` + `model`（`models.rs:41-54`）；图片翻译无备用源；文本翻译除 Bing `cn`->`www` 域名回落外，**引擎间无任何失败自动回落（Fallback）**，报错直接中断。 | `models.rs:41-54`<br>`translate_engine.rs:38-59` |
| **2. 离线 OCR 与离线翻译** | **完全缺失**。无任何本地 OCR（如 PaddleOCR/Tesseract/ONNX）或离线翻译模型/词典，断网即不可用。 | `Cargo.toml:10-49`<br>`api.rs:28-70` |
| **3. 一键切换对比原文、鼠标划选复制译文、多张钉屏贴图** | **仅实现 1/3**：<br>✅ 选区内**右键切换原文/译文**（PR #8，`capture_window.rs:770-781`、`capture.js:242-249`）。<br>❌ **无法鼠标划选复制原位译文**：译文是整张 JPEG 像素图，无文本层或透明选区框。<br>❌ **不支持多张钉屏贴图**：全局单实例 `CaptureHandler` 与单 `OVERLAY_WINDOW_LABEL`，新截图会关闭/覆盖旧结果。 | `capture_window.rs:235-282, 577-579`<br>`commands.rs:25-26` |
| **4. 原生 Wayland 一等支持** | **残缺/不可用**。依赖 `screenshots`（Wayland 兼容性差）和 `winit` 普通窗口（无法像 `wlr-layer-shell` 那样全屏置顶覆盖、无跨屏坐标），仍依赖 X11 专属的 `XQueryPointer` 与 `override_redirect`，Ubuntu Wayland 下已有用户报无法使用（Issue #30）。 | `capture.rs:71-84, 409-438`<br>`capture_window.rs:357-363`<br>Issue #30 |
| **5. 轻量文本翻译浮窗（智能中英互译、多源并排对比、单词词典、历史记录）** | **实现极简，核心能力缺失**：<br>- 有独立主窗文本翻译框，但每次仅调用**单一**引擎，**无多源并排对比**。<br>- 虽有 `auto` 检测，但**无智能中英互译**（目标语言固定，输入中文译中文需手动点 `⇄` 交换）。<br>- **无单词词典 UI**（仅 `alternatives` 简单标签）；**无文本翻译历史 UI**（`history.json` 只存截图翻译且前端未提供历史查看界面）。 | `ui/app.js:443-483, 717-747`<br>`commands.rs:167-179, 1294-1297` |
| **6. 设置页结构与配置路径清晰度** | **交互体验差**：设置面板内嵌在主窗口底部（非独立标签页/弹窗），展开/切换引擎时通过 `resize_main_window` 强行改变主窗口高度，导致全屏/拉大窗口时布局错乱或窗口自增高（Issue #23、#27）；界面未展示 `settings.json` 存储路径，不支持导入导出。 | `ui/app.js:66-105, 620-633`<br>Issue #23, Issue #27 |

---

## 7. Scano 可直接借鉴的点与 License 审查

### 7.1 值得 Scano 借鉴的设计与代码位置

1. **有道免 Key 图片翻译协议与请求构造**（`src-tauri/src/api.rs:16-70, 202-223`）：可作为 Scano 前期快速验证或在线兜底源之一（但 Scano 若要实现「划选复制译文」与「离线/自定义排版」，需重点解析其 `resRegions[].transLines` 与 `boundingBox` 自行渲染，而非直接贴 `image`）。
2. **X11 无边框全屏遮罩的实战避坑**（`src-tauri/src/capture_window.rs:149-231, 343-363` & `src-tauri/src/capture.rs:159-239, 483-588`）：
   * X11 下用 `xcb::randr::GetMonitors` 替代 `display-info` 避免分数缩放丢像素；
   * 遮罩窗必须设置 `override_redirect` + `Notification` 绕过 GNOME 顶栏偏移，并显式用 `SetInputFocus` 获取及归还焦点，否则 `Esc` 失效或关闭后桌面假死。
3. **首帧预绘制防白闪与状态防穿透**（`src-tauri/src/capture_window.rs:410-446, 541-554`）：窗口 `set_visible(true)` 前先向 `softbuffer` 写入暗化首帧；右键取消放在 `ElementState::Released` 处理，防止按下关闭窗口后 `MouseUp` 穿透触发底层窗口右键菜单。
4. **输入法组合态（IME）防抢翻守卫**（`ui/app.js:585-605`、`ui/ime-guards.mjs`）：通过 `compositionstart`/`compositionend` 阻止在输入法候选阶段误触发翻译或吞掉回车键。
5. **内置多引擎免 Key 签名算法参考**（`src-tauri/src/builtin_translate.rs:37-53, 148-418`）：Microsoft `X-MT-Signature`（HMAC-SHA256）、iCiba、Transmart、Bing（`bing_translate.rs`）的纯 Rust 实现可直接参考。

### 7.2 License 审查（重要法律风险提示）

* **声明情况**：仓库 `README.md:114-116` 仅写明了 `## 许可证\n\nMIT`，但仓库根目录**缺失正式的 `LICENSE` 文件**，`src-tauri/Cargo.toml` 中也未声明 `license` 字段。
* **复用与合规建议**：
  * 按照 GitHub 开源惯例，作者在 README 声明了 MIT，通常允许免费使用、修改、分发及商用，前提是保留原版权声明与 MIT 许可文本。
  * **风险点**：由于缺少 `LICENSE` 文件与版权年份/作者主体声明，严格法律意义上属于「许可声明不完整」。**建议 Scano 仅借鉴其公开协议细节（如 HTTP 接口签名算法、X11/Windows API 调用思路），全部用 Scano 自己的纯 Rust 原生架构重写，避免直接复制粘贴其源码文件**；若确需直接复用某段代码（如 `builtin_translate.rs` 中的第三方签名实现，其本身也注明来自 `STranslate`），应追溯上游源码许可并做好归属标注。
