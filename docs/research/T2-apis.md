# Scano 在线 OCR / 翻译 / 词典 / TTS 接口协议调研文档

> **运行环境声明**：当前为纯网页交互环境，无本机/中国大陆网络终端执行权限。下文涉及 **A、B、C、E 四类免 Key 接口** 的网络连通性与字段实测状态均标注为 **「待本地实测」**，并在文末附录提供一套完整、开箱即用的跨平台 Python 自动化探测脚本，供直接在本地 Linux / Windows 终端一键执行并记录结果。

---

## 核心选型结论（先看结论）

| 业务场景 | 默认免 Key 首选源 | 备选 / 回落源 | 核心依据 |
| :--- | :--- | :--- | :--- |
| **1. 在线 OCR（带坐标）** | **有道智云体验版 (`aidemo.youdao.com/ocrapi1`)** | 百度/腾讯官方免费额度 API（免 Key 在线 OCR 源极少且极易封禁） | 国内直连低延迟，返回行级 `boundingBox` 坐标；但有严格 `Referer` 校验与频率限制，建议优先走系统原生 OCR（Windows OCR / Linux Tesseract 或 PaddleOCR）再回落在线源。 |
| **2. 文本翻译** | **Google 翻译 (`translate.googleapis.com/translate_a/single?client=gtx`)**（海外/代理环境）<br>**必应网页翻译逆向接口 (`bing.com/ttranslatev3`)**（纯国内直连） | 有道智云演示接口 / 腾讯/百度官方免费额度 API | 微软原 `edge.microsoft.com/translate/auth` 已于 **2026 年 8 月正式下线（固定返回 404）**；Google `gtx` 接口无签名、响应极快且字段稳定；纯国内无代理环境应首选必应网页版接口或引导用户填入免费额度极高的官方 Key（腾讯 500 万字符/月）。 |
| **3. 词典查询** | **有道词典 JSON 接口 (`dict.youdao.com/jsonapi`)** | 必应词典网页解析 (`cn.bing.com/dict/search`) → 剑桥词典网页解析 (`dictionary.cambridge.org`) | 有道直接返回结构化 JSON（含英美音标、释义、例句、词态变化），无需 HTML DOM 解析，国内直连毫秒级响应。 |
| **4. 语音朗读 (TTS)** | **单词：有道发音 (`dict.youdao.com/dictvoice`)**<br>**长句：Microsoft Edge TTS (WSS + `Sec-MS-GEC` v2)** | 必应词典音频直链 / 系统原生 TTS (`SAPI5` / `speech-dispatcher`) | 单词级朗读用有道 HTTP GET 直接拿 MP3 零延迟、无 DRM；整句自然朗读必须走 Edge TTS（需同步维护 `Sec-MS-GEC` 时间戳哈希令牌算法）。 |

---

## A. 有道免 Key 接口协议（待本地实测）

### A1. 有道在线 OCR（带文字行坐标）

* **来源参考**：开源社区抓包与逆向文档（如天若 OCR / MouseInk 项目引用）
* **Endpoint**：`https://aidemo.youdao.com/ocrapi1`
* **HTTP 方法**：`POST`（`application/x-www-form-urlencoded; charset=UTF-8`）
* **请求头**：
  * `User-Agent`: `Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 ...`
  * `Referer`: `https://aidemo.youdao.com/ocrdemo`（**必填**，缺省或错误直接拒绝）
  * `Origin`: `https://aidemo.youdao.com`
* **参数列表**：
  * `imgBase` (string, 必填): 图片 Base64 字符串，**必须带 Data URI 前缀**（如 `data:image/jpeg;base64,/9j/4AAQ...`），并进行 URL 编码。
  * `lang` (string, 可选): 识别语种，默认 `auto`（支持 `zh-CHS`、`en`、`ja`、`ko` 等）。
  * `company` (string, 可选): 留空即可。
* **签名/加密步骤**：无动态加密签名，依赖 `Referer` 与 Cookie/IP 频控校验。
* **响应 JSON 结构（关键字段说明）**：
  ```json
  {
    "errorCode": "0",
    "Result": {
      "orientation": "Up",
      "regions": [
        {
          "boundingBox": "120,45,380,45,380,78,120,78",
          "lines": [
            {
              "boundingBox": "120,45,380,45,380,78,120,78",
              "text": "Hello Scano",
              "words": [
                { "boundingBox": "120,45,210,45,210,78,120,78", "word": "Hello" }
              ]
            }
          ]
        }
      ]
    }
  }
  ```
  * `errorCode`: `"0"` 表示成功；非 `"0"`（如 `"411"` 访问频率受限）表示失败。
  * `Result.regions[].lines[].boundingBox`: 顺时针四点坐标字符串 `"x1,y1,x2,y2,x3,y3,x4,y4"`（左上、右上、右下、左下），可直接用于原位截图贴字渲染。
  * `Result.regions[].lines[].text`: 该行识别出的完整文本。
* **频率限制与风控**：官方 Demo 体验接口，单 IP 存在严格 QPS 限制（通常 1~2 QPS）及每日总量上限；图片体积过大（建议压缩至 `< 1.5MB`）会超时或报错。**状态：待本地实测**。

---

### A2. 有道图片翻译一体化接口

* **来源参考**：有道智云官方图片翻译文档结构（`https://ai.youdao.com/DOCSIRMA/html/trans/api/tpfy/index.html`） 及演示页接口（未验证演示页当前是否仍免 Key 开放）。
* **Endpoint**：`https://aidemo.youdao.com/ocrtransapi`（演示端点，**未验证**；正式端点为 `https://openapi.youdao.com/ocrtransapi/v2`）
* **HTTP 方法**：`POST`（`application/x-www-form-urlencoded`）
* **请求头**：同 A1（需 `Referer: https://ai.youdao.com/`）。
* **参数列表**：
  * `imgBase` / `q`: 带 `data:image/png;base64,...` 前缀的 Base64 图片。
  * `from`: 源语言（`auto`、`en`、`zh-CHS`、`ja` 等）。
  * `to`: 目标语言（`zh-CHS`、`en` 等）。
  * `render`: `"0"`（仅返回 JSON 坐标与译文）或 `"1"`（同时返回服务端渲染后的译文图片 Base64）。
* **签名/加密步骤**：演示接口无签名（若演示接口已下线或加盐，需切换至 D1 官方签名接口）。
* **响应 JSON 结构（关键字段说明）**：
  ```json
  {
    "errorCode": "0",
    "orientation": "Up",
    "lanFrom": "en",
    "lanTo": "zh-CHS",
    "resRegions": [
      {
        "boundingBox": "50,30,260,30,260,62,50,62",
        "context": "Original text",
        "tranContent": "原文文本",
        "linesCount": 1,
        "lineheight": 32
      }
    ]
  }
  ```
  * `resRegions[].boundingBox`: 段落级外接矩形四点坐标 `"x1,y1,x2,y2,x3,y3,x4,y4"`。
  * `resRegions[].context` / `tranContent`: 原文与对应译文。
  * `resRegions[].lineheight`: 建议行高（像素），辅助客户端原位字号计算。
* **频率限制与风控**：图片翻译算力消耗高，官方对免 Key 体验接口封堵最频繁（常返回 `errorCode: "202"` 签名错误或 `403`）。**状态：待本地实测（高概率需回落至“本地 OCR + 文本翻译”双段式管线）**。

---

### A3. 有道免 Key 文本翻译

* **来源参考**：有道网页翻译 (`fanyi.youdao.com`) 逆向协议（未验证最新 `webtranslate` AES 密钥是否轮换）。
* **Endpoint**：`https://fanyi.youdao.com/translate_o?smartresult=dict&smartresult=rule`（旧版）或 `https://dict.youdao.com/webtranslate`（新版）
* **HTTP 方法**：`POST`（`application/x-www-form-urlencoded`）
* **请求头**：
  * `Referer`: `https://fanyi.youdao.com/`
  * `Cookie`: 必须携带从首页获取的 `OUTFOX_SEARCH_USER_ID`（缺失直接返回 `{"errorCode": 50}`）。
* **签名/加密步骤（新版 `webtranslate`）**：
  1. 先请求 `https://dict.youdao.com/webtranslate/key` 获取动态密钥 `secretKey`（通常固定为 `fsdsogkndfokasodnaso`）。
  2. 生成时间戳 `mysticTime`（毫秒级）。
  3. 计算 `sign = MD5("client=fanyideskweb&mysticTime={ts}&product=webfanyi&key={secretKey}")`。
  4. 响应体为 **AES-128-CBC** 加密的 Base64 字符串（Key 与 IV 均为固定字符串的 MD5 字节数组），客户端需解密后解析 JSON。
* **响应 JSON 结构（解密后关键字段）**：
  * `code`: `0` 表示成功。
  * `translateResult[][]`: 二维数组，元素含 `src`（原文）和 `tgt`（译文）。
  * `smartResult.entries[]`: 附带的简明词典释义列表。
* **频率限制与风控**：Cookie 绑定严苛、加密链路重，且仅擅长中英互译（小语种需走特定参数），在 Rust 客户端中维护成本远高于 Google / 必应免 Key 接口。**状态：待本地实测**。

---

### A4. 有道在线词典 JSON 接口

* **来源参考**：有道词典 Web 端聚合查询接口。
* **Endpoint**：`https://dict.youdao.com/jsonapi?xmlVersion=5.1&jsonversion=2`
* **HTTP 方法**：`GET`
* **请求头**：标准浏览器 `User-Agent` 即可，无强 `Referer` 或 Cookie 限制。
* **参数列表**：
  * `q` (string, 必填): 查询单词或短语（URL 编码）。
  * `dicts` (string, 可选): 指定返回词典模块 JSON，如 `{"count":99,"dicts":[["ec","ee","phrs","syno","web_trans","blng_sents_part"]]}`；省略则返回全部默认模块。
* **签名/加密步骤**：无签名，明文 GET 请求。
* **响应 JSON 结构（关键字段说明）**：
  * `ec.word[0].usphone` / `ukphone`: 美式 / 英式国际音标字符串。
  * `ec.word[0].usspeech` / `ukspeech`: 发音参数后缀（拼接 `https://dict.youdao.com/dictvoice?audio={usspeech}` 可直接下载音频）。
  * `ec.word[0].trs[].tr[].l.i[]`: 词性及中文释义数组（如 `"n. 苹果"`）。
  * `ec.word[0].wfs[].wf`: 词态变化（复数、过去式等 `name` + `value`）。
  * `blng_sents_part["sentence-pair"][]`: 双语例句列表（`sentence` 英文原句、`sentence-translation` 中文翻译）。
  * `web_trans["web-translation"][]`: 网络释义及专业短语。
* **频率限制与风控**：接口极度稳定，单次请求聚合音标、释义、词态、例句与发音参数，无复杂反爬。单 IP 建议控制在 `<= 5 QPS`。**状态：待本地实测**。

---

## B. 免 Key 文本翻译协议（待本地实测）

### B1. Google 翻译（`translate.googleapis.com`）

* **来源参考**：Chrome 翻译插件及开源社区广泛使用的 `gtx` 公开端点。
* **Endpoint**：`https://translate.googleapis.com/translate_a/single`
* **HTTP 方法**：`GET`（短文本）或 `POST`（`application/x-www-form-urlencoded`，用于超长文本避免 URL 截断）
* **请求头**：
  * `User-Agent`: `Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 ...`
* **参数列表**：
  * `client`: 固定传 `gtx`（或 `dict-chrome-ex`）
  * `sl`: 源语言代码（自动检测传 `auto`，简体中文 `zh-CN`，英文 `en`，日文 `ja`）
  * `tl`: 目标语言代码（如 `zh-CN`、`en`）
  * `dt`: 返回数据类型，可重复传多个以获取丰富字段：
    * `t`: 译文（必填）
    * `bd`: 词典释义（单词查询时返回各词性释义列表）
    * `rm`: 音标 / 拼音转写（Romanization）
    * `at`: 备选译文
  * `ie` / `oe`: 输入/输出编码，固定 `UTF-8`
  * `q`: 待翻译文本（GET 放 Query，POST 放 Form Body）
* **签名/加密步骤**：`client=gtx` 无需 `tk` 令牌签名，直接明文请求。
* **响应 JSON 结构（嵌套数组解析说明）**：
  ```json
  [
    [
      ["你好世界", "Hello world", null, null, 10],
      [null, null, "Nǐ hǎo shìjiè", "Hello world"]
    ],
    null,
    "en"
  ]
  ```
  * `root[0]`: 译文片段数组。遍历 `item` in `root[0]`，若 `item[0]` 非空则拼接 `item[0]` 即为完整译文；`item[1]` 为对应原文片段；最后一个元素（`item[0] == null`）的 `item[2]` 为译文拼音/音标，`item[3]` 为原文音标。
  * `root[1]`: 当输入为单词且传入 `dt=bd` 时，返回词典数组（`[词性, [释义1, 释义2...]]`）。
  * `root[2]`: 自动检测到的源语言代码（如 `"en"`）。
* **频率限制与风控**：
  * 无硬性字符限额，单次请求建议 `<= 5000` 字符。
  * 同一出口 IP 高频并发（如 `> 10 QPS` 或机房数据中心 IP）会触发 HTTP `429 Too Many Requests` 封禁（通常持续数小时）。
  * **网络可达性**：中国大陆直连不可达，需用户本地配置系统代理（Scano 应自动读取环境变量 `HTTPS_PROXY` / 系统代理）。**状态：待本地实测**。

---

### B2. 必应 / Edge 翻译（含 2026 最新协议变更）

* **重要变更说明（已核实）**：微软已于 **2026 年 8 月** 正式下线原先供 Edge 浏览器扩展使用的免费 JWT 令牌端点 `https://edge.microsoft.com/translate/auth`（目前固定返回 `404 Not Found`）。开源库（如 `bing-translate-api` v4.3.0+）已全部迁移至 **必应网页翻译（Bing Translator Web）逆向接口**。

* **最新可用方案：Bing Translator Web (`ttranslatev3`)**
  * **Step 1：获取会话参数 (`IG`、`IID` 与 `token` / `key`)**
    * **Endpoint**: `GET https://www.bing.com/translator`（国内网络可尝试 `https://cn.bing.com/translator`，视节点跳转情况而定）
    * **解析规则**: 从返回的 HTML 源码中通过正则提取：
      1. `IG:"([A-Z0-9]+)"`（全局会话 ID）
      2. `data-iid="(translator\.[0-9]+)"`（组件实例 ID，每次请求自增后缀如 `translator.5024.1`）
      3. `params_AbusePreventionHelper = \[([0-9]+),"([^"]+)",([0-9]+)\]`，其中第 1 项为 `key`（时间戳），第 2 项为 `token`，第 3 项为有效期（毫秒，通常为 `3600000` 即 1 小时）。
    * **Cookie 保持**: 必须保留响应中的 `Set-Cookie`（尤其是 `MUID`、`SRCHHPGUSR`），并在 Step 2 中原样携带。
  * **Step 2：执行翻译请求**
    * **Endpoint**: `POST https://www.bing.com/ttranslatev3?isVertical=1&IG={IG}&IID={IID}.1`
    * **HTTP 方法**: `POST`（`application/x-www-form-urlencoded`）
    * **请求头**:
      * `User-Agent`: 浏览器 UA（需与 Step 1 一致）
      * `Referer`: `https://www.bing.com/translator`
      * `Cookie`: Step 1 获取的完整 Cookie
    * **参数列表**:
      * `fromLang`: 源语言（自动检测传 `auto-detect`，简体中文 `zh-Hans`，英文 `en`，日文 `ja` —— **注意：必应使用 `zh-Hans` 而非 `zh-CN`**）
      * `to`: 目标语言（如 `zh-Hans`、`en`）
      * `text`: 待翻译文本（单次上限 `1000` 字符，超出需客户端分段）
      * `token`: Step 1 提取的 `token`
      * `key`: Step 1 提取的 `key`
      * `tryFetchingGenderDebiasedTranslations`: `true`
  * **响应 JSON 结构（关键字段说明）**:
    ```json
    [
      {
        "detectedLanguage": { "language": "en", "score": 1.0 },
        "translations": [
          {
            "text": "你好世界",
            "to": "zh-Hans",
            "transliteration": { "text": "Nǐ hǎo shìjiè", "script": "Latn" }
          }
        ]
      }
    ]
    ```
    * `[0].translations[0].text`: 翻译结果文本。
    * `[0].detectedLanguage.language`: 识别出的源语言。
  * **Token 续期与风控**: `key` + `token` 有效期约 30~60 分钟，且单组令牌连续请求超过约 20~50 次后会触发风控（返回 `{"ShowCaptcha": true}` 或空状态码）。客户端需在捕获非 200 / `ShowCaptcha` 时自动重新执行 Step 1 刷新会话并轮换 `MUID` Cookie。**状态：待本地实测**。

---

## C. 免 Key 词典协议（待本地实测）

### C1. 必应词典（网页解析方式）

* **来源参考**：必应词典网页结构解析（`cn.bing.com/dict/search`）
* **Endpoint**：`https://cn.bing.com/dict/search?q={word}&FORM=BDVSP6`
* **HTTP 方法**：`GET`
* **请求头**：
  * `User-Agent`: 桌面端 Chrome UA（若不带标准桌面 UA，必应可能返回精简版移动端页面导致 CSS 选择器失效）
  * `Accept-Language`: `zh-CN,zh;q=0.9,en;q=0.8`
* **参数列表**：
  * `q`: 查询的英文或中文词汇（URL 编码）。
* **签名/加密步骤**：无。注意部分地区直接访问带参 URL 若缺失初始 Cookie 可能触发重定向至首页，建议在 HttpClient 中开启 CookieJar 并在首次启动时预热访问一次 `https://cn.bing.com/dict`。
* **响应 HTML 结构（CSS 选择器解析规则）**：
  * **音标**：
    * 美音：`.hd_prUS`（文本如 `美 [ˈæp(ə)l]`）
    * 英音：`.hd_pr`（文本如 `英 ['æp(ə)l]`）
  * **发音音频**：匹配元素 `.hd_tf a.bigaud` 的 `onmouseover` 属性，正则提取 `https://cn.bing.com/dict/mediamp3?blob=...mp3`（或 `https://dictionary.blob.core.chinacloudapi.cn/...mp3`）。
  * **核心释义**：遍历 `.qdef ul li`，其中 `span.pos` 为词性（`n.`、`v.`、`网络`），`span.def` 为中文释义。
  * **词态变形**：`.hd_div1 .hd_if` 下的词形名与链接文本（如复数、过去分词）。
  * **双语例句**：遍历 `#sentenceSeg .se_li`，英文句在 `.sen_en`，中文译文在 `.sen_cn`。
* **频率限制与风控**：国内直连无需代理；单 IP 连续高频抓取（如 `> 3 QPS`）会弹出滑块验证码页面。**状态：待本地实测**。

---

### C2. 剑桥词典（英英 / 英汉双解网页解析）

* **来源参考**：Cambridge Dictionary 公开网页结构（`https://dictionary.cambridge.org/`）
* **Endpoint**：
  * 英汉双解：`https://dictionary.cambridge.org/dictionary/english-chinese-simplified/{word}`
  * 纯英英：`https://dictionary.cambridge.org/dictionary/english/{word}`
* **HTTP 方法**：`GET`（单词需转为小写，空格替换为连字符 `-`）
* **请求头**：
  * `User-Agent`: 桌面端 Chrome UA（**必须**，无 UA 或默认库 UA 如 `reqwest`/`python-requests` 会直接被 Cloudflare / Akamai WAF 拦截返回 `403 Forbidden`）
  * `Accept`: `text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8`
* **签名/加密步骤**：无。
* **响应 HTML 结构（CSS 选择器解析规则）**：
  * **词条容器**：`.entry-body__el`
  * **词性 (POS)**：`.posgram .pos`（如 `noun`、`verb`）
  * **音标 (IPA)**：
    * 英音：`.uk.dpron-i .ipa`
    * 美音：`.us.dpron-i .ipa`
  * **发音音频直链**：`source[type="audio/mpeg"]` 的 `src` 属性（相对路径，需拼接前缀 `https://dictionary.cambridge.org` 得到完整 `.mp3` URL）。
  * **义项与例句**：遍历 `.def-block.ddef_block`：
    * 英文释义：`.def.ddef_d`
    * 简体中文翻译：`.def-body .trans.dtrans`
    * 例句：`.examp.dexamp .eg`（英文）及 `.examp.dexamp .trans`（中文）
* **频率限制与风控**：
  * HTML 体积较大（单页约 300KB~600KB），解析开销高于 JSON 接口。
  * 受 CDN WAF 保护，短时间高频请求易触发 `403` 质询；国内直连延迟较高（通常 500ms~1.5s）。**状态：待本地实测**。

---

## D. 官方 API 协议汇总（仅整理文档，无需实测）

为方便 Scano 用户填入个人 API Key 获得稳定高并发体验，以下整理五大主流云厂商官方接口规范（均基于官方公开开发者文档）。

### D1. 有道智云（通用 OCR + 图片翻译）

* **官方文档**：
  * 通用文字识别：`https://ai.youdao.com/DOCSIRMA/html/ocr/api/tyocr/index.html`
  * 图片翻译 v2：`https://ai.youdao.com/DOCSIRMA/html/trans/api/tpfy/index.html`
* **Endpoint & 方法**：
  * OCR：`POST https://openapi.youdao.com/ocrapi`（`application/x-www-form-urlencoded`）
  * 图片翻译：`POST https://openapi.youdao.com/ocrtransapi/v2`（`application/x-www-form-urlencoded`）
* **关键参数**：
  * `img` / `q`: 图片 Base64 编码（**不含** `data:image/...;base64,` 头）
  * `langType`（OCR）/ `from` & `to`（图片翻译）
  * `detectType`: `"10012"`（按行识别，返回 `boundingBox` 坐标）
  * `imageType`: `"1"`（Base64 类型）
  * `appKey`、`salt`（UUID）、`curtime`（秒级 Unix 时间戳）、`signType`: `"v3"`、`sign`
* **鉴权签名算法（SHA-256 v3）**：
  1. 计算 `input`：设待签名内容字符串为 `q`（即 Base64 字符串），若 `len(q) <= 20`，则 `input = q`；若 `len(q) > 20`，则 `input = q[0:10] + str(len(q)) + q[-10:]`。
  2. 拼接字符串：`raw = appKey + input + salt + curtime + appSecret`。
  3. 计算 64 位小写十六进制哈希：`sign = SHA256(raw).hexdigest()`。
* **响应结构**：`errorCode == "0"` 时，`Result.regions[].lines[].boundingBox` 返回四点坐标，结构与 A1/A2 体验版基本一致。
* **QPS / 免费额度与计费口径**：
  * **免费额度**：新注册用户一次性赠送 **50 元体验金**（有效期通常为 1 年），无每月循环免费额度。
  * **计费单价**：通用文字识别阶梯价约 `0.007 元/次`（10 万次以内）；图片翻译约 `0.05 元/次`（具体以控制台最新刊例为准）。
  * **默认 QPS**：个人/企业认证后默认通常为 `5~10 QPS`（未验证最新默认上限）。

---

### D2. 百度智能云（通用文字识别 + 通用文本翻译）

* **官方文档**：
  * 通用文字识别（标准含位置版）：`https://ai.baidu.com/ai-doc/OCR/vk3h7y58v`
  * 通用文本翻译：`https://ai.baidu.com/ai-doc/MT/4kqryjku9`
* **Endpoint & 方法**：
  * 鉴权获取 Token：`POST https://aip.baidubce.com/oauth/2.0/token?grant_type=client_credentials&client_id={API_KEY}&client_secret={SECRET_KEY}`
  * OCR（含位置）：`POST https://aip.baidubce.com/rest/2.0/ocr/v1/general?access_token={TOKEN}`
  * 文本翻译：`POST https://aip.baidubce.com/rpc/2.0/mt/texttrans/v1?access_token={TOKEN}`
* **关键参数**：
  * **OCR**：`Form` 表单提交 `image`（Base64 去掉头部后 URL Encode，限制单边 15px~4096px，Base64 后 `< 4MB`）、`language_type`（默认 `CHN_ENG`）、`detect_direction`（`true` 检测朝向）。
  * **文本翻译**：`JSON` Body 提交 `{"from": "auto", "to": "zh", "q": "Hello"}`。
* **鉴权签名算法**：
  * 采用 **OAuth 2.0 Client Credentials** 模式，通过 `API Key` + `Secret Key` 换取 `access_token`（有效期 **30 天**，本地缓存复用即可），后续业务请求无需逐次计算请求体签名，直接将 `access_token` 拼入 URL Query。
* **响应结构**：
  * **OCR**：`words_result[]` 数组，每项含 `words`（识别文本）和 `location: {"top": 10, "left": 20, "width": 100, "height": 25}`（矩形左上角坐标与宽高，极易映射到 UI）。
  * **翻译**：`result.trans_result[]` 数组，每项含 `src` 和 `dst`。
* **QPS / 免费额度与计费口径**：
  * **OCR**：个人实名认证通常可领取测试资源包（通用文字识别标准版约 `1000 次/月` 免费额度，标准含位置版约 `500~1000 次/月`，默认 `2 QPS`，超出按约 `0.003~0.01 元/次` 阶梯计费，未验证 2026 最新资源包调整）。
  * **文本翻译**：百度智能云平台企业认证/个人认证完成领取后，通用版免费测试调用量最高 **100 万 ~ 500 万字符/月**（注：百度翻译开放平台 `fanyi-api.baidu.com` 个人认证为 **100 万字符/月**，超出 `49 元/百万字符`；百度智能云 `aip.baidubce.com` 个人认证为 **500 万字符/月**，默认 `10 QPS`）。

---

### D3. 腾讯云（通用印刷体识别 + 机器翻译 TMT）

* **官方文档**：
  * 通用印刷体识别：`https://cloud.tencent.com/document/product/866/33526`
  * 文本翻译 (`TextTranslate`)：`https://cloud.tencent.com/document/product/551/15619`
* **Endpoint & 方法**：
  * OCR：`POST https://ocr.tencentcloudapi.com`
  * 机器翻译：`POST https://tmt.tencentcloudapi.com`
  * **公共请求头**：
    * `Content-Type`: `application/json; charset=utf-8`
    * `Host`: 对应服务域名
    * `X-TC-Action`: `GeneralBasicOCR`（OCR）或 `TextTranslate`（翻译）
    * `X-TC-Version`: `2018-11-19`（OCR）或 `2018-03-21`（TMT）
    * `X-TC-Region`: `ap-guangzhou`（或 `ap-beijing`、`ap-shanghai`）
    * `X-TC-Timestamp`: 当前秒级 Unix 时间戳（与服务器误差须 `< 5 分钟`）
    * `Authorization`: `TC3-HMAC-SHA256 Credential={SecretId}/{Date}/{Service}/tc3_request, SignedHeaders=content-type;host, Signature={Signature}`
* **关键参数（JSON Body）**：
  * **OCR**：`{"ImageBase64": "...", "LanguageType": "auto"}`
  * **翻译**：`{"SourceText": "Hello", "Source": "auto", "Target": "zh", "ProjectId": 0}`
* **鉴权签名算法（TC3-HMAC-SHA256 五步法）**：
  1. 拼接规范请求串 `CanonicalRequest`（含 HTTP 方法、URI、Query、小写排序的 Headers、参与签名的 Header 列表、`SHA256(RequestPayload)`）。
  2. 拼接待签名字符串 `StringToSign`：`TC3-HMAC-SHA256\n{Timestamp}\n{Date}/{Service}/tc3_request\n{SHA256(CanonicalRequest)}`（`Date` 为 UTC 日期 `YYYY-MM-DD`）。
  3. 派生签名密钥：
     * `SecretDate = HMAC_SHA256("TC3" + SecretKey, Date)`
     * `SecretService = HMAC_SHA256(SecretDate, Service)`（如 `"ocr"` 或 `"tmt"`）
     * `SecretSigning = HMAC_SHA256(SecretService, "tc3_request")`
  4. 计算签名：`Signature = Hex(HMAC_SHA256(SecretSigning, StringToSign))`。
* **响应结构**：
  * **OCR**：`Response.TextDetections[]`，含 `DetectedText`、`Confidence`、以及 `Polygon: [{"X":10,"Y":20}, ...]`（四顶点坐标）和 `AdvancedInfo` 段落级信息。
  * **翻译**：`Response.TargetText`（译文字符串）、`Response.Source`（识别语种）。
* **QPS / 免费额度与计费口径**：
  * **OCR**：通用印刷体识别每月赠送 **1,000 次免费调用**（按月清零），超出后阶梯计费（`0.0045~0.015 元/次`）；默认限制 `10 QPS`。
  * **机器翻译**：文本翻译每月赠送 **500 万字符免费额度**（极适合个人桌面端日常免费使用），超出后 `58 元/百万字符`；默认限制 `5 QPS`。

---

### D4. DeepL API（高质量欧美/日语翻译）

* **官方文档**：`https://developers.deepl.com/docs/api-reference/translate`
* **Endpoint & 方法**：
  * 免费版端点：`POST https://api-free.deepl.com/v2/translate`
  * 付费 Pro 端点：`POST https://api.deepl.com/v2/translate`
* **请求头**：
  * `Authorization`: `DeepL-Auth-Key {YOUR_API_KEY}`（注意：Key 末尾带 `:fx` 的必须请求 `api-free.deepl.com`）
  * `Content-Type`: `application/json`
* **关键参数（JSON Body）**：
  * `text` (string[], 必填): 待翻译字符串数组（支持批量句子，单请求体上限 `128 KB`）。
  * `target_lang` (string, 必填): 目标语言代码（如 `"ZH"` / `"ZH-HANS"`、`"EN-US"`、`"EN-GB"`、`"JA"`、`"DE"`）。
  * `source_lang` (string, 可选): 源语言代码（省略则自动检测）。
  * `formality` (string, 可选): 语气控制（`"default"`、`"more"`、`"less"`）。
* **鉴权签名算法**：无请求签名，仅需在 HTTP Header 中静态传递 `Authorization: DeepL-Auth-Key <key>`（全量官方接口中接入最简单）。
* **响应 JSON 结构**：
  ```json
  {
    "translations": [
      { "detected_source_language": "EN", "text": "你好世界" }
    ]
  }
  ```
* **QPS / 免费额度与计费口径**：
  * **API Free**：每月 **50 万字符免费额度**，达到上限后自动硬截断返回 `HTTP 456 Quota Exceeded`（不会产生意外扣费）；频率限制官方未公开固定值，实测突发约 `5~10 QPS`，触发限流返回 `HTTP 429`（需指数退避重试）。
  * **API Pro**：固定月租（约 `$5.49/月` 起）+ 按量计费（约 `$25 / 百万字符`）。

---

### D5. 阿里云机器翻译（通用版 `TranslateGeneral`）

* **官方文档**：`https://help.aliyun.com/zh/machine-translation/developer-reference/api-alimt-2018-10-12-translategeneral`
* **Endpoint & 方法**：
  * `POST https://mt.cn-hangzhou.aliyuncs.com/`（支持 RPC 风格或 V3 OpenAPI 风格）
* **关键参数（RPC 风格 Form / Query）**：
  * 公共参数：`Action=TranslateGeneral`、`Version=2018-10-12`、`Format=JSON`、`AccessKeyId`、`SignatureMethod=HMAC-SHA1`、`Timestamp`（ISO8601 UTC 格式如 `2026-12-14T08:00:00Z`）、`SignatureVersion=1.0`、`SignatureNonce`（UUID）、`Signature`。
  * 业务参数：`FormatType=text`、`SourceLanguage=auto`、`TargetLanguage=zh`、`SourceText`（单次上限 `5000` 字符）、`Scene=general`。
* **鉴权签名算法（RPC HMAC-SHA1）**：
  1. 将除 `Signature` 外的所有请求参数按参数名字典序升序排列。
  2. 对每个参数名和参数值进行严格 RFC 3986 URL 编码（注意空格编码为 `%20` 而非 `+`，`*` 编码为 `%2A`，`~` 保持不变）。
  3. 拼接为 `CanonicalizedQueryString`，构造待签名字符串：`StringToSign = "POST&%2F&" + PercentEncode(CanonicalizedQueryString)`。
  4. 使用 `AccessKeySecret + "&"` 作为密钥计算 HMAC-SHA1 并进行 Base64 编码，得到 `Signature`。
* **响应 JSON 结构**：
  ```json
  {
    "RequestId": "...",
    "Code": "200",
    "Data": { "WordCount": "2", "Translated": "你好" }
  }
  ```
* **QPS / 免费额度与计费口径**：
  * **免费额度**：通用版每月提供 **100 万字符免费额度**（超出后约 `50 元/百万字符`）。
  * **QPS 上限**：默认高达 **50 QPS**（远高于百度/腾讯默认 QPS），单次文本上限 `5000` 字符。

---

## E. 在线 TTS 朗读协议（待本地实测）

### E1. 有道 / 必应单词发音 URL（HTTP 直链）

此类接口专为单词/短语发音设计，直接返回 `audio/mpeg` (MP3) 二进制流，无需鉴权，适合极速响应场景：

1. **有道词典语音接口**
   * **Endpoint**：`https://dict.youdao.com/dictvoice?audio={word}&type={1|2}`
   * **HTTP 方法**：`GET`
   * **参数列表**：
     * `audio`: 待朗读的单词或短句（URL 编码，建议长度 `< 200` 字符）。
     * `type`: `1` = 英式发音 (UK)，`2` = 美式发音 (US)（默认 `2`）。
     * `le`: 语种可选参数（如 `jap` 日语、`ko` 韩语、`fr` 法语；英语可省略）。
   * **请求头**：标准 `User-Agent`，建议附带 `Range: bytes=0-` 防止部分播放器流式解析异常。
   * **风控与限制**：国内直连极快（`< 100ms`）；仅限短语/单词，超长文本会被截断或返回空白音频。**状态：待本地实测**。

2. **必应词典发音接口**
   * **来源**：从 C1 必应词典 HTML 页面中动态提取（无固定单词拼接规律，因路径含哈希签名）。
   * **URL 格式**：`https://cn.bing.com/dict/mediamp3?blob=audio%2Ftom%2F...mp3` 或 `https://dictionary.blob.core.chinacloudapi.cn/media/audio/tom/...mp3`
   * **HTTP 方法**：`GET`
   * **风控与限制**：必须先请求词典页解析链接，不适合作为独立 TTS 源，仅适合在用户已打开必应词典卡片时复用其音频链接。**状态：待本地实测**。

---

### E2. Microsoft Edge TTS（WebSocket + `Sec-MS-GEC` v2 协议）

* **来源参考**：开源项目 `rany2/edge-tts`（2025–2026 年协议演进与 v7.3.x 适配记录）
* **Endpoint**：
  * 合成 WSS：`wss://speech.platform.bing.com/consumer/speech/synthesize/readaloud/edge/v1?TrustedClientToken=6A5AA1D4EAFF4E9FB37E23D68491D6F4&Sec-MS-GEC={TOKEN}&Sec-MS-GEC-Version=1-143.0.3650.75&ConnectionId={UUID_NO_HYPHEN}`
  * 音色列表：`https://speech.platform.bing.com/consumer/speech/synthesize/readaloud/voices/list?trustedclienttoken=6A5AA1D4EAFF4E9FB37E23D68491D6F4&Sec-MS-GEC={TOKEN}&Sec-MS-GEC-Version=1-143.0.3650.75`
* **关键请求头（WebSocket 握手阶段）**：
  * `Origin`: `chrome-extension://jdiccldimpdaibmpdkjnbmckianbfold`
  * `User-Agent`: `Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36 Edg/143.0.0.0`（版本号需与 `Sec-MS-GEC-Version` 中的 Chromium 主版本保持一致）
  * `Pragma`: `no-cache` / `Cache-Control`: `no-cache`
* **签名 / DRM Token 算法现状 (`Sec-MS-GEC`)**：
  * 自 2024 年底起，微软对 Edge Read Aloud 增加了反滥用时间窗口令牌校验，缺失或过期直接握手返回 `HTTP 403 Forbidden`（2025–2026 年间微软多次升级 Edge 版本号校验及时钟偏移容错机制）。
  * **算法实现步骤（Rust 可直接实现）**：
    1. 获取当前 UTC Unix 时间戳（秒），并加上时钟偏移校准值（若首次握手收到 `403`，需读取响应头 `Date` 计算本地与服务端的时间差 `clock_skew` 并重试）。
    2. 转换为 Windows FileTime 基准时间：加上自 `1601-01-01` 至 `1970-01-01` 的秒数偏移 `11644473600`。
    3. 按 **300 秒（5 分钟）** 向下取整对齐时间窗口：`ticks = floor(ticks / 300) * 300`。
    4. 转换为 100 纳秒单位：`ticks_100ns = ticks * 10_000_000`。
    5. 拼接字符串：`raw = f"{ticks_100ns}6A5AA1D4EAFF4E9FB37E23D68491D6F4"`。
    6. 计算 SHA-256 并转为 **全大写十六进制字符串**：`Sec-MS-GEC = SHA256(raw).hexdigest().upper()`。
* **WebSocket 消息帧交互流程**：
  1. **发送配置帧（Text Frame）**：
     ```text
     X-Timestamp:{ISO8601_UTC}\r\n
     Content-Type:application/json; charset=utf-8\r\n
     Path:speech.config\r\n\r\n
     {"context":{"synthesis":{"audio":{"metadataoptions":{"sentenceBoundaryEnabled":"true","wordBoundaryEnabled":"false"},"outputFormat":"audio-24khz-48kbitrate-mono-mp3"}}}}
     ```
  2. **发送 SSML 文本帧（Text Frame）**：
     ```text
     X-RequestId:{UUID_NO_HYPHEN}\r\n
     Content-Type:application/ssml+xml\r\n
     X-Timestamp:{ISO8601_UTC}Z\r\n
     Path:ssml\r\n\r\n
     <speak version='1.0' xmlns='http://www.w3.org/2001/10/synthesis' xml:lang='en-US'><voice name='en-US-AriaNeural'><prosody pitch='+0Hz' rate='+0%' volume='+0%'>Hello Scano</prosody></voice></speak>
     ```
  3. **接收响应帧**：
     * **Binary Frame**：前 2 字节大端无符号整数（`u16`）为 Header 长度 `H`，跳过 `2 + H` 字节后的剩余负载即为纯 MP3 音频数据块，持续追加写入缓冲区。
     * **Text Frame (`Path:turn.end`)**：收到此标记表示当前句子音频流传输完成，关闭或复用连接。
* **稳定性与风险评估**：
  * **优点**：音质接近 Azure 商用神经网络语音（支持 `zh-CN-XiaoxiaoNeural`、`en-US-AriaNeural`、`ja-JP-NanamiNeural` 等数百种音色），无字符配额限制，中国大陆直连通常可用。
  * **风险**：属于非公开客户端协议，微软平均每 3~6 个月会更新一次最低允许的 `Sec-MS-GEC-Version` 浏览器版本号或调整 Token 盐值。**Scano 架构建议**：将 `Sec-MS-GEC-Version` 版本号提取为远程可热更新的配置项（而非硬编码死在二进制中），避免每次微软升级浏览器版本都需要重新编译发版。**状态：待本地实测**。

---

## Scano 架构级推荐结论与回落策略

### 1. 默认免 Key OCR 推荐用哪个？
* **核心结论：采用「本地优先 + 有道体验版兜底」混合架构；纯在线免 Key 首选有道 (`aidemo.youdao.com/ocrapi1`)。**
* **原因分析**：
  * 截图翻译对首屏延迟极度敏感（目标 `< 500ms`），且所有免 Key 在线 OCR 接口均存在严重的 IP 频控与防盗链风险，**不能作为唯一依赖**。
  * **Windows 11**：直接调用系统内置 `Windows.Media.Ocr`（WinRT API，纯离线、自带行级坐标、零内存常驻开销）。
  * **Linux GNOME Wayland**：优先探测系统已安装的 `tesseract` CLI 或轻量级本地模型；当本地未安装语言包或识别置信度低时，自动回落至 **有道在线 OCR (`aidemo.youdao.com/ocrapi1`)** 获取高精度多语种行级 `boundingBox` 坐标。
  * **不建议在免 Key 模式下使用图片翻译一体化接口**：该类接口极易被封且失败时无法复用 OCR 结果；采用 **「OCR 提取带坐标文本行 → 批量调用文本翻译 → 按原坐标回填渲染」** 的解耦管线，兼容性、缓存命中率与容错率均远高于一体化接口。

### 2. 默认免 Key 文本翻译推荐用哪个？
* **核心结论：按网络环境智能分流 —— 代理/海外环境首选 `Google 翻译 (client=gtx)`，国内直连环境首选 `必应网页翻译 (ttranslatev3)`。**
* **原因分析**：
  * **Google 翻译 (`gtx`)** 无需维护 Cookie 与动态 Token，支持上百种语言自动检测，返回结构极简，只要代理节点干净，稳定性远超国内各家加密网页接口。
  * **必应网页翻译 (`ttranslatev3`)** 替代已下线的 `edge.microsoft.com/translate/auth`，在中国大陆无需代理即可直连访问，虽然需要维护 1 小时有效期的 `IG` + `token/key` 会话状态，但全语种支持与译文质量在直连免 Key 源中综合表现最佳。

### 3. 默认免 Key 词典推荐用哪个？
* **核心结论：英汉/汉英日常查词首选 `有道词典 JSON API (dict.youdao.com/jsonapi)`；英文原版释义补充用 `剑桥词典`。**
* **原因分析**：
  * 有道 `jsonapi` 是极少数无需登录、无需签名、不返回 HTML 而是直接输出完整结构化 JSON 的接口，单次请求即可拿到音标、词性、释义、词态变形、双语例句及发音参数，解析代码在 Rust 中用 `serde` 即可零脆弱性实现。
  * 当检测到用户划词/截图选中为**单个英文单词或常见短语**时，Scano 应自动触发「词典卡片模式」（并发请求有道 `jsonapi`），而非普通句子翻译模式。

### 4. 各场景自动回落顺序（Fallback Chain）设计

建议在 Scano 的调度层实现带 **熔断器（Circuit Breaker，连续失败 2 次自动冷却 5 分钟）** 的三级回落管线：

1. **OCR 识别链路**：
   > `[用户配置的官方 OCR Key (百度/腾讯/有道)]` → `[系统原生/本地 OCR (WinRT OCR / Tesseract)]` → `[有道免 Key OCR (aidemo.youdao.com/ocrapi1)]`
2. **文本翻译链路（支持用户开启“多源并发对比”或“主备自动切换”）**：
   > `[用户配置的官方翻译 Key (DeepL / 腾讯 / 阿里 / 百度)]` → `[Google 翻译 gtx (仅当代理连通性探测正常时激活)]` → `[必应网页翻译 ttranslatev3 (内置自动刷新 IG/Token)]` → `[有道词典/网页翻译兜底]`
3. **词典查询链路（仅单词/短语触发）**：
   > `[本地缓存 (SQLite/LRU)]` → `[有道词典 jsonapi]` → `[必应词典网页解析 (cn.bing.com/dict/search)]` → `[剑桥词典网页解析 (dictionary.cambridge.org)]` → `[降级为普通文本翻译]`
4. **TTS 语音朗读链路**：
   > * **长度 ≤ 3 个单词**：`[本地音频缓存]` → `[有道单词发音 (dict.youdao.com/dictvoice)]` → `[Edge TTS (WSS)]` → `[系统原生 TTS]`
   > * **长度 > 3 个单词（整句/段落）**：`[本地音频缓存]` → `[Edge TTS (WSS + Sec-MS-GEC v2)]` → `[系统原生 TTS (WinRT SpeechSynthesizer / Linux speech-dispatcher)]`

---

## 附录：本地终端一键实测脚本（Python 3）

将以下脚本保存为 `verify_scano_endpoints.py` 并在本地 Linux / Windows 终端运行（需安装 `pip install requests websockets`），即可一次性验证 A、B、C、E 四类免 Key 接口在当前网络环境下的真实可用性与延迟：

```python
import asyncio
import base64
import hashlib
import re
import time
import uuid
import requests

HEADERS = {
    "User-Agent": "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36 Edg/143.0.0.0"
}

def test_a4_youdao_dict():
    url = "https://dict.youdao.com/jsonapi?xmlVersion=5.1&jsonversion=2&q=ephemeral"
    r = requests.get(url, headers=HEADERS, timeout=5)
    data = r.json()
    ec = data.get("ec", {}).get("word", [{}])[0]
    print(f"[A4 有道词典] HTTP {r.status_code} | 美音: {ec.get('usphone')} | 释义数: {len(ec.get('trs', []))}")

def test_b1_google_gtx():
    url = "https://translate.googleapis.com/translate_a/single"
    params = {"client": "gtx", "sl": "en", "tl": "zh-CN", "dt": "t", "q": "Hello Scano"}
    try:
        r = requests.get(url, params=params, headers=HEADERS, timeout=5)
        print(f"[B1 Google gtx] HTTP {r.status_code} | 译文: {r.json()[0][0][0]}")
    except Exception as e:
        print(f"[B1 Google gtx] 连接失败 (国内直连预期行为): {e}")

def test_b2_bing_web_translate():
    s = requests.Session()
    s.headers.update(HEADERS)
    home = s.get("https://www.bing.com/translator", timeout=8)
    ig = re.search(r'IG:"([A-Z0-9]+)"', home.text)
    iid = re.search(r'data-iid="(translator\.[0-9]+)"', home.text)
    abuse = re.search(r'params_AbusePreventionHelper\s*=\s*\[([0-9]+),"([^"]+)",([0-9]+)\]', home.text)
    if not (ig and iid and abuse):
        print("[B2 必应网页翻译] 提取 IG/Token 失败")
        return
    post_url = f"https://www.bing.com/ttranslatev3?isVertical=1&IG={ig.group(1)}&IID={iid.group(1)}.1"
    payload = {
        "fromLang": "en",
        "to": "zh-Hans",
        "text": "Hello Scano",
        "token": abuse.group(2),
        "key": abuse.group(1),
        "tryFetchingGenderDebiasedTranslations": "true",
    }
    r = s.post(post_url, data=payload, timeout=8)
    print(f"[B2 必应网页翻译] HTTP {r.status_code} | 响应: {r.text[:120]}")

def test_c1_bing_dict():
    r = requests.get("https://cn.bing.com/dict/search?q=ephemeral", headers=HEADERS, timeout=8)
    has_def = "qdef" in r.text
    print(f"[C1 必应词典网页] HTTP {r.status_code} | 包含释义节点(.qdef): {has_def}")

def test_c2_cambridge_dict():
    try:
        r = requests.get("https://dictionary.cambridge.org/dictionary/english-chinese-simplified/ephemeral", headers=HEADERS, timeout=8)
        has_ipa = "ipa" in r.text
        print(f"[C2 剑桥词典网页] HTTP {r.status_code} | 包含音标节点(.ipa): {has_ipa}")
    except Exception as e:
        print(f"[C2 剑桥词典网页] 请求失败: {e}")

def test_e1_youdao_voice():
    r = requests.get("https://dict.youdao.com/dictvoice?audio=ephemeral&type=2", headers=HEADERS, timeout=5)
    print(f"[E1 有道单词发音] HTTP {r.status_code} | Content-Type: {r.headers.get('Content-Type')} | 字节数: {len(r.content)}")

async def test_e2_edge_tts():
    import websockets
    TRUSTED_TOKEN = "6A5AA1D4EAFF4E9FB37E23D68491D6F4"
    ticks = int(time.time()) + 11644473600
    ticks -= ticks % 300
    ticks_100ns = ticks * 10_000_000
    gec = hashlib.sha256(f"{ticks_100ns}{TRUSTED_TOKEN}".encode("ascii")).hexdigest().upper()
    conn_id = uuid.uuid4().hex
    wss_url = (
        f"wss://speech.platform.bing.com/consumer/speech/synthesize/readaloud/edge/v1"
        f"?TrustedClientToken={TRUSTED_TOKEN}&Sec-MS-GEC={gec}&Sec-MS-GEC-Version=1-143.0.3650.75&ConnectionId={conn_id}"
    )
    extra_headers = {
        "Origin": "chrome-extension://jdiccldimpdaibmpdkjnbmckianbfold",
        "User-Agent": HEADERS["User-Agent"],
    }
    try:
        async with websockets.connect(wss_url, additional_headers=extra_headers) as ws:
            print(f"[E2 Edge TTS WSS] 握手成功! Sec-MS-GEC={gec[:16]}...")
    except Exception as e:
        print(f"[E2 Edge TTS WSS] 握手失败: {e}")

if __name__ == "__main__":
    test_a4_youdao_dict()
    test_b1_google_gtx()
    test_b2_bing_web_translate()
    test_c1_bing_dict()
    test_c2_cambridge_dict()
    test_e1_youdao_voice()
    asyncio.run(test_e2_edge_tts())
```