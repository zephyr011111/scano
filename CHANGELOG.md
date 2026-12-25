# Changelog

所有重要版本变更记录均按时间倒序整理于此。

## [1.1.9] - 2026-12-25

### 修复与优化
- **增强段首括弧小标题容错与译文兜底**：支持 OCR 全/半角括号混配（`【...]` / `[...】`），放宽英文括弧标签长度上限至 48 字符，并在渲染层为译文段首明确的 `【...】` / `「...」` / `『...』` 标签增加兜底加粗，避免个别条目因源文 OCR 漏认括号而丢失加粗。
- **精简设置页本地识别说明**：去除独显/核显误导表述，改为简洁提示「低配置电脑建议直接使用云端在线识别」。

---

## [1.1.8] - 2026-12-25

### 排版与引导优化
- **完善结构化小标题与段首括弧标签加粗规则**：参考 MinerU / Docling / GB/T 9704 中文排版规范，新增段首括弧标签识别（`【...】`、`[...]`、`「...」`、`『...』`，独立成行整段加粗、后接正文仅加粗段首标签，自动过滤 `[1]` 类数字引用），并补齐 `第X章/节`、`一、`、`（一）`、`1.1` 多级编号、`Chapter/Section/Part N`、Markdown `# ` 与短全大写英文标题的自动加粗判定。
- **补充本地识别硬件配置适用说明**：在「离线能力」与「文字识别」设置页明确提示本地识别速度依赖本机硬件（独显或中高端 CPU 通常快于云端；核显/低配办公机建议直接使用云端在线识别）。

---

## [1.1.7] - 2026-12-25

### Windows 架构级根治（内存骤降 + DirectML 防挂死）
- **Windows 统一采用按需独立 `_ocr_worker` 子进程（无黑框 `CREATE_NO_WINDOW`）**：取消开机强制加载全部 OCR 模型，主进程 `scano.exe` 常驻内存从 ~1.5 GB 降至常规 ~40–60 MB；截图框选时按需拉起，空闲 3 分钟自动退出由系统 100% 彻底回收全部 DirectML / ONNX 内存；更新模型不再被主进程锁住 DLL。
- **DirectML 防挂死与控内存调优**：Windows DirectML 禁用大词表 `GPU-ArgMax`（规避 DirectML 驱动挂死），优化级别设为 `Level1`（避免动态 shape 布局融合锁死），识别批大小收紧至 `8`，并跳过多余的多宽度 bucket 预热，大幅压低峰值内存。
- **硬超时自动熔断回退**：`_ocr_worker` 增加 12 秒识别硬超时（预热 15 秒）；若任意显卡/驱动下 DirectML 挂死，watchdog 立即强杀子进程并自动切换 CPU worker 完成识别，彻底杜绝永远卡在「翻译中」。

---

## [1.1.6] - 2026-12-25

### 关键修复（彻底解决 Windows DirectML 加载与加速）
- **修复 `graph_optimization_level is not valid` 加载失败**：`ort 2.0.0-rc.15` 将 `GraphOptimizationLevel::Level3` 映射为 `ORT_ENABLE_LAYOUT (= 3)`（ONNX Runtime 1.23+ 新增），导致在 1.22.1 运行时上报错失败。现双保险修复：`FastRecognizer` 改为全版本通用的 `GraphOptimizationLevel::All`（`99`），同时在 `patches/ort` 中按 `api-23` 门控 `Level3` 映射（`api-22` 下映射为 `ORT_ENABLE_ALL`），确保已下载 1.22.1 DLL 的机器升级即用、无需重下模型。
- **Windows DirectML 运行时升级至 `1.24.4`**：与 Linux 端保持一致并完整匹配 `ort-sys` 8 槽位 `OrtDmlApi`；Windows 下改为显式 DirectML 配置（禁用 `parallel_execution` 与 `memory_pattern`）与单次探测，消除静默吞错；禁止回退到系统旧版 `System32\onnxruntime.dll`。
- **预热与更新体验优化**：`warmup_network` 并发执行 Bing 与本地 OCR 预热（不再串行等待联网）；存在待更新模型时跳过启动预热避免提前锁 DLL；Windows 更新已加载 DLL 后明确提示重启生效且不再被保存提示覆盖；本地 OCR 失败回退云端时不再重复重试一次本地 OCR。

---

## [1.1.5] - 2026-12-25

### 关键修复（Windows 本地极速识别）
- **根治 Windows x64 误解压 ARM64 `onnxruntime.dll` 导致本地识别完全无法加载的严重 Bug**：`Microsoft.ML.OnnxRuntime.DirectML` NuGet 包内 `runtimes/win-arm64/native/onnxruntime.dll` 排在 `win-x64` 之前，原先解压条件误匹配了第一个 `/onnxruntime.dll`，导致 x64 Windows 加载 DLL 报 `os error 193` 并静默回退云端 OCR。现改为严格按目标架构路径精确匹配。
- **PE 架构自动自检**：Windows 下自动校验磁盘上 `onnxruntime.dll` 的 PE Machine 头是否匹配当前系统架构；若残留旧版错误架构 DLL，设置页自动标为「有新版可更新」引导一键替换。
- **消除加载失败黑盒**：`load_with_ep` 任意早期失败（含 DLL 加载失败）都会写入设置页实时运行状态，不再静默吞错。

---

## [1.1.4] - 2026-12-25

### 修复与体验优化
- **修复 Windows DirectML 静默回退 CPU 问题**：为 `FastRecognizer` 的 DirectML 会话补齐官方硬性要求的 `parallel_execution = false` 与 `memory_pattern = false`，并显式绑定 `device_id(0)` + `error_on_failure()`，恢复 Windows DirectML GPU + GPU-ArgMax 加速并消除静默回退黑盒。
- **补齐 Windows 悬浮层与贴图工具栏「离线/」标识**：当使用本地识别模型时，Windows 悬浮层与贴图工具栏统一显示「离线/火山」等前缀，与 Linux 保持一致。
- **设置页直显当前是否开启 GPU 加速**：在「离线能力」页实时展示当前实际生效的加速状态（绿色「GPU 加速」徽章或橙色「CPU 模式」徽章及具体回退原因），支持 Windows 与 Linux。

---

## [1.1.3] - 2026-12-25

### 修复与优化
- **修复 Windows 更新/清理本地识别模型报 `拒绝访问 (os error 5)`**：当进程已加载 `onnxruntime.dll` 时，更新或清理改用 Windows 安全的「先重命名移出 `.old.<pid>`、再原子移入新文件」策略（失败自动回滚，并在后续下载/清理时自动清除残留 `.old` 文件），同时在下载前卸载旧会话并清理旧版 `rec.argmax` 缓存。
- **旧版模型显式更新提示**：检测到旧版识别模型（PP-OCRv5 或缺少 `layout.onnx` 版面模型）时，设置页明确显示「有新版可更新」徽章与「更新本地识别模型」主按钮，不再仅显示「重新下载」。

---

## [1.1.2] - 2026-12-25

### 架构精简、性能与体积优化
- **统一字体栈与依赖瘦身**：全工作区统一至 `cosmic-text 0.15`（移除重复的 `cosmic-text 0.12` + `fontdb 0.16` 栈）；移除 `regex`、`hex` 及未使用的 `reqwest`/`serde` 依赖，精确裁剪 `tokio` 特性并按平台门控 `winit`/`softbuffer`；Linux Release 二进制体积由 `33.11 MiB` 缩减至 **`29.80 MiB`（-10.0%）**。
- **消除双 Tokio 运行时与热路径开销**：`scano-app` 启动期临时运行时在进入 `iced::daemon` 前释放，后台常驻线程数与匿名内存显著下降；为 Linux GNOME 代理探测增加 10 秒 TTL 缓存，缓存应用图标解码结果，消除渲染逐像素对比度重复计算与流式 OCR 切片克隆。
- **核心模块去重与代码治理**：清理 `scano-win/src/selector.rs` 及已下线翻译源死代码；抽离统一代理/鉴权配置、并发翻译扇出、原/译文划选命中检测、窗口关闭生命周期清理及共享 UI 组件，拆分设置页与文本浮窗巨型渲染函数；更新架构维护文档并扩充至 116 项单元测试。

### Linux 托盘与全局快捷键完善
- **Linux 托盘自动恢复**：`ksni` 托盘启用 `.assume_sni_available(true)`，在锁屏期间重启或开机自启早于 GNOME AppIndicator 扩展就绪时自动监听并恢复托盘图标。
- **打通 XDG Portal 全局快捷键**：新增后台常驻 `GlobalShortcuts` 会话，启动时静默接管已有绑定并持续监听 `Activated` 信号分发「截图翻译 / 截图识字 / 文本翻译浮窗」；设置页按钮复用该会话并兼容 GlobalShortcuts v2 `ConfigureShortcuts` 弹窗。
- **设置页绝对路径命令**：Linux 自定义快捷键推荐命令自动填充当前可执行文件绝对路径，避免非 `PATH` 目录安装后复制命令无法触发。

### 问题修复
- 修复窗口管理器直接关闭文本浮窗时 TTS 未停止、关闭 OCR 识字窗未持久化窗口尺寸，以及重复导出配置时 `.tmp` 冲突报错等问题。

---

## [1.1.1] - 2026-12-25

### 视觉渲染与窗口阴影修复
- **Linux Wayland 窗口立体阴影与无瑕圆角**：为 Linux 无边框窗口启用柔和外阴影，移植 Figma / Zed GPUI 同款 2D 解析高斯圆角阴影算法；启用 `iced` `web-colors` 并强制优先选用 8-bit Alpha 表面格式（`Bgra8Unorm / Rgba8Unorm`），彻底根治 Wayland 下 `Bgra8UnormSrgb` 预乘溢白导致的圆角白缝与 `Rgb10a2Unorm` 2-bit Alpha 量化导致的阴影丢失问题。
- **贴图圆角与阴影精修**：修复纯阴影层沿圆角弧线被挖空导致的边缘凹陷缝隙，并在图片最上层绘制 1px 抗锯齿圆角收口描边；同时修复 `iced_wgpu` 带阴影矩形像素对齐偏移与 `image.wgsl` 圆角坐标符号问题。

### 排版与交互优化
- **放宽小标题与段内前缀加粗判定**：`PP-DocLayout-M` 标题置信度门槛由 `0.80` 调优至 `0.55` 并支持 1–2 行，新增同页相对字号（≥ 1.18× 正文中位字号）标题兜底；段内前缀支持单行与单逗号标题并放宽中译后正文长度门槛。
- **设置页命名与引导优化**：「文字识别」与「离线能力」页统一使用直白中文命名（「本地极速识别」「有道在线识别」），明确提示启用本地识别可显著加快识别速度且支持国内免代理高速下载；下载完成后自动加入引擎列表并提供一键「设为默认识别」。
- **Linux Wayland 快捷键防卡死**：为 `xdg-desktop-portal` 截图请求增加 6 秒超时与主动关闭句柄，主状态机增加 10 秒自愈兜底，根治偶发顶栏共享屏幕图标挂起导致快捷键失效的问题。

---

## [1.1.0] - 2026-12-24

### 本地 OCR 性能与精度大升级
- **独立 DET / REC 推理引擎 + GPU 端 CTC ArgMax**：绕开黑盒推理路径，使用纯 Rust 在 `rec.onnx` 尾部自动注入标准 `ArgMax` + `ReduceMax` 算子（兼容 opset 11–18+，异常时自动回退），将 GPU→CPU 显存回传数据量从 ~140 MB 压缩至 ~15 KB，实测 REC 推理提速 **23%–27%** 且识别结果 **100% 逐字无损**。
- **固定阶梯宽度分桶 + WebGPU 缓冲池调优**：采用 `[320, 480, 640, 896, 1280, 1600, 2048, 3200]` 固定阶梯分桶并自动合并相邻小桶，配合 WebGPU `BufferCacheMode::Bucket` 与预热编译，消除长短行混排导致的显存重分配抖动。
- **4K 高分屏 DET 分辨率自适应上限**：检测阶段长边封顶 `1920px`（REC 裁剪仍取原分辨率无损 RGB），实测 2560px 大图整体耗时从 `571 ms` 降至 **`404 ms`（-29.2%）**。
- **长图首段优先流式渲染（Linux & Windows）**：新增 `_ocr_worker` 多帧流式协议与 `process_stream` 流水线；多段长截图优先识别顶部 1–2 段（实测 **`126 ms`** 首批出结果）并立即并发翻译渲染，后续完整帧自动复用首批译文缓存不重复请求。
- **并行 AI 视觉版面分段（`PP-DocLayout-M`）**：`PP-DocLayout-M` 全程与 GPU `DET + REC` 并行（零额外等待），引入分级信任策略（叶节点高置信度直信 + 内部双栏走廊检测 + 几何聚类兜底），大幅提升多段、列表与悬挂缩进场景的分段与字号准确率。
- **Linux 双显卡隔离与框选期异步预热**：主 GUI 进程保持锁集显不唤醒独显，独立 `_ocr_worker` 子进程按需在 Vulkan WebGPU 独显运行并在空闲 10 分钟后自动退出释放显存；进入截图框选即异步预热隐藏冷启动耗时。
- **全平台免代理国内高速下载**：本地 OCR 模型走 ModelScope 魔搭社区，ONNX Runtime 运行时（Windows DirectML / Linux 核心库与 WebGPU EP）优先走阿里云 / 清华 TUNA / 华为云国内镜像并自动回退官方源。

### 翻译、排版与清理
- **在线翻译提速**：火山翻译启用 HTTP 连接池复用并新增 512 条内存译文缓存。
- **排版与粗体规则收紧**：收紧整段标题与段内前缀加粗判定条件（宁缺毋滥，杜绝正文误加粗）；修复悬挂缩进圆点重复与首行基线对齐问题。
- **移除本地翻译模块**：移除体积大且质量/速度不及在线免费源的实验性本地翻译模块，精简安装包体积与设置界面（保留旧配置反序列化兼容）。

### 发布与打包
- **多格式正式安装包**：GitHub Releases 现自动构建并发布 Windows `.exe` / `.zip`、Linux `.rpm`（Fedora/RHEL/openSUSE）、Linux `.deb`（Debian/Ubuntu）以及 Linux 便携单文件与 SHA256 校验和。

---

## [1.0.0] - 2026-12-22

- 首个正式版本发布：原位截图翻译、1+1 极简文本翻译与词典（剑桥 / 有道 / 离线 ECDICT）、Microsoft Edge Neural TTS、截图识字、PixPin 风格贴图交互、Windows 单 HWND + DX12 DirectComposition 零闪烁透明渲染与 Linux Wayland 原生支持。
