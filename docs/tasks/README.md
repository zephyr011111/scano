# Scano 任务看板

需求文档：`docs/requirements.md`（所有执行者必须先读）

| 任务 | 内容 | 产出 | 依赖 |
| :--- | :--- | :--- | :--- |
| T1 | Glance 源码调研 | `docs/research/T1-glance.md` | 无 |
| T2 | 在线 OCR/翻译/词典接口协议 | `docs/research/T2-apis.md` | 无 |
| T3 | Rust 技术栈可行性 | `docs/research/T3-rust-stack.md` | 无 |
| T4 | 原位排版算法调研 | `docs/research/T4-layout.md` | 无 |
| T5 | MVP 架构与分阶段计划 | 指挥者验收 T1-T4 后编写 | T1-T4 |

T1–T4 互相独立，可同时交给不同的 AI 执行。用法：让 AI「读取 docs/tasks/Tn.md 并执行」。

## 通用规则（每个任务书都适用）
- 中文输出；结论先行。
- 每个关键结论附来源（仓库文件路径+行号，或官方文档 URL）。
- 不确定的标「未验证」，不许编造。
- 只写调研文档，不写项目代码、不建工程、不改 `docs/requirements.md`。
- 本机环境：Fedora 45 / GNOME 51 / Wayland；中国大陆网络（需要时走代理 `127.0.0.1:7890`）。
