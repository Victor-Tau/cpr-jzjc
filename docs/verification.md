# v3.9.0 本地验证

使用 [CPR 3.72.0-rc.2 的 SDK 和 CLI](https://github.com/zyycn/codex-proxy-rs/commit/3ba32a0be4d941e073207a4a6a8064304f83c9de)。测试使用实际插件进程、模拟宿主与模拟模型响应，未在生产 CPR 上安装。

- Rust 43 项单元测试、1 项宿主兼容测试、格式检查和 Clippy 通过。清单只接受 3.72.0-rc.2，RPC v9、middleware v7、scheduler v6。
- x86_64 共通过 192 项 RPC 用例。ARM64 在 QEMU 下通过 9 项专项回归，覆盖分片、调度、主动与被动 `top_p`、队列、Key 预检和停用保护。
- 协商 128 KiB 分片，测试大请求与短调度请求交错、分片中途取消，以及显式 `top_p` 字段名或数值跨片。模拟 SSE 和 WebSocket 的上游观测，构造 created 与 completed 数值不同的响应，确认被动采样取首个有效值，主动检测优先取 completed。
- 两个架构均通过 `cpr-plugin check`、安装包摘要、ELF 架构、资源、注册和进程内评分验证。分别使用已发布的 v3.8.0 同架构安装包与本地 v3.9.0 包共享模拟宿主状态，验证设置、计划、下一次执行时间、历史、指纹库和提交幂等性。升级未重复发送模型请求。
- 预检未授权、回包身份不符或服务异常均未执行模型请求。模拟 Key、调度策略、额度等错误，以及旧版待执行的一般拒绝停用操作，均未停用账户。
- 前端类型检查、构建、API 测试和 Chromium 界面回归通过。

# v3.8.0 本地验证

本次核对了 CPR [3.70.1 RC1](https://github.com/zyycn/codex-proxy-rs/commit/08c84d05c1aa424c8d2649482c2e0d66c70cc8ad) 和 [RC2](https://github.com/zyycn/codex-proxy-rs/commit/033213444a6cec04f6e0046dc710c39e4f5a55f1) 的 SDK 变更，两版协议均为 RPC v9。SDK 和打包工具沿用 CPR 3.70.0 正式版。清单使用单个 SemVer 范围，数字 RC 序号小于上界中的字母标识符。范围也能匹配部分更早的 3.70.1 预发布标识，仅对 RC 系列声明支持，排除 3.70.1 正式版。

- Rust 43 项单元测试、1 项宿主兼容测试、格式检查和 Clippy 通过。评分一致性测试对照与内置检测器相同提交的 14 组上游结果。
- Linux x86_64 通过 186 项模拟宿主 RPC 测试。覆盖完整账户快照、排班、过载退避、批次恢复、存储满额、删除中断和进度增量更新。
- 从本地构建的 v3.7.2 安装包升级至 v3.8.0，配置、计划、历史和指纹库保留，未重复执行模型请求。
- 两个安装包均通过摘要、资源和 ELF 架构校验。x86_64 包通过进程内评分，ARM64 在 QEMU 下通过六项模拟宿主测试，包含指纹评分与被动筛选。
- 前端类型检查、构建、API 测试和 Chromium 界面回归通过。另以中文字体检查 1440、1100、390、320 像素宽的队列工具栏。

本地构建关闭了跨模块链接时优化。验证使用模拟宿主和模型响应，未连接真实账户或部署到生产 CPR。后续 RC 发布时仍需核对协议和接口变化。

# v3.7.2 本地验证

SDK 与官方打包器固定到 [CPR 3.70.0 正式版](https://github.com/zyycn/codex-proxy-rs/commit/e110812fe1b6726459ce709ec11e7cb4f59c9643)。对比 RC4 和正式版，插件 SDK、运行时和 CLI 源码一致。清单兼容性测试接受 RC4 与正式版，排除 RC3 及更早版本和 3.70.1。

- 41 项 Rust 单元测试、1 项清单兼容性测试、格式检查、Clippy、前端生产构建与 API 分页测试通过。
- Linux x86_64 安装包通过插件能力与管理页面注册校验、进程内评分和 181 项模拟宿主 RPC 回归。覆盖 RPC v9 握手、调用上下文、超过 64 KiB 的错误详情、独立二进制错误正文、Base64 头值、256 KiB HTTP 正文分块和小窗口下的流式分片重组。
- 使用 v3.7.1 与 v3.7.2 的 x86_64 安装包共享模拟状态，确认跨 RPC 版本升级保留配置、计划、检测历史和指纹库，未重复执行已提交的任务。
- 两种架构均通过安装包摘要、资源和 ELF 校验。ARM64 交叉编译包在 QEMU 下通过 6 项回归，覆盖音频错误、被动检测、请求透传、分片流和回调调度。

验证使用模拟宿主和模拟账户，未连接生产环境。

---

# v3.7.1 本地验证

SDK 和官方打包器均来自 [CPR 3.70.0-rc.3](https://github.com/zyycn/codex-proxy-rs/commit/b55c84cc09514687134e5ab42fb395e0614f6346)。打包器拒绝 v3.7.0 的旧清单，接受新版的 `middleware v7` 和 `attempt` 阶段声明。RPC 协议仍为 7。

- 41 项 Rust 单元测试、1 项清单兼容性测试、格式检查、Clippy、前端生产构建和 API 分页测试通过。
- Linux x86_64 安装包通过全部 180 项模拟宿主 RPC 回归。被动检测覆盖 `account_relation` 的 `unknown`、`same` 和 `different`，换号后按实际账户分别计数。
- 使用 v3.7.0 与 v3.7.1 的 x86_64 安装包共享模拟状态，确认升级保留配置、计划、历史和指纹库，未重复检测。
- 两种架构均通过安装包摘要、资源和 ELF 校验。ARM64 交叉编译包通过 QEMU 下的 4 项测试，覆盖账户计数、请求透传、主动评分和被动触发复测。

未在真实 CPR 宿主安装或访问真实账户。3.70.0 正式版仅验证清单版本匹配。

---

# v2.3.0 本地验证

本次验证使用 Rust 1.99.1、CPR 3.68.0-rc.1 SDK 和同提交的打包工具。Linux x86_64 安装包通过资源摘要、ELF、管理协议和进程内评分验证。测试在模拟宿主执行，没有连接真实账户或生产数据库。本地未构建 ARM64。

- Rust 单元测试 35 项、清单兼容性 1 项及 Clippy 严格检查通过。
- 安装包解出的二进制通过 122 项 RPC 回归。覆盖优先级与并发、旧计划迁移、移组保护、复测自动移回、写入中断、存储轮换及回退。
- 前端在本地 Node 22.24 下完成类型检查、生产构建、API 分页测试和 Chromium 桌面及移动宽度回归。工作流仍使用 Node 24。
- 使用 2.2.1 和 2.3.0 安装包共享模拟状态，验证升级后保留配置、执行时间、历史和当前库。通过原始上游分片校验及应用检测器 `fcb574e118f6`，预计在线存储 10,395,386 字节，连续回退和显式清理后降级验证通过。

---

# v2.1.16 验证记录

宿主范围为 CPR `>=3.66.0-rc.0, <=3.66.0`。发布平台为 Linux x86_64 和 ARM64，要求 glibc 2.36+。

## 兼容性核对

插件 SDK 与官方打包工具固定到 [CPR v3.66.0-rc.1](https://github.com/zyycn/codex-proxy-rs/commit/c932b964fb39b9c32db4f8336c7712bcff37eb86)。插件协议仍为 7，私有状态声明保持不变。

前后端检测代码与 v2.1.15 相同。兼容性测试使用 SDK 解析清单，验证多个 3.66.0 RC、正式版和携带构建信息的版本均可匹配，并排除其他版本线。正式版尚未发布，已验证的范围限于清单匹配和 RC 的 SDK 合同。

插件不改写 CPR 运行设置，也不依赖 `same_account_transient_retry.max_retries`。过载回归使用 CPR 3.66.0-rc.1 的错误详情格式，验证错误码和等待时间仍能进入报告。

## 发布验证

GitHub Actions 负责构建两个 Linux 架构，并运行前端构建、Rust 检查、API 和打包后 RPC 检查。发布任务在两个架构构建成功并校验安装包及 SHA-256 后上传附件。

RPC 回归覆盖过载错误码触发、大型指纹库写入和回退、超出预算时保留已有版本。[发布工作流](https://github.com/Victor-Tau/cpr-jzjc/actions/workflows/build.yml)

## 历史验证

[2.1.13](https://github.com/Victor-Tau/cpr-jzjc/blob/v2.1.13/docs/verification.md)、[2.1.12](https://github.com/Victor-Tau/cpr-jzjc/blob/v2.1.12/docs/verification.md)、[2.1.11](https://github.com/Victor-Tau/cpr-jzjc/blob/v2.1.11/docs/verification.md)、[2.1.10](https://github.com/Victor-Tau/cpr-jzjc/blob/v2.1.10/docs/verification.md)、[2.1.9](https://github.com/Victor-Tau/cpr-jzjc/blob/v2.1.9/docs/verification.md)、[2.1.8](https://github.com/Victor-Tau/cpr-jzjc/blob/v2.1.8/docs/verification.md)、[2.1.7](https://github.com/Victor-Tau/cpr-jzjc/blob/v2.1.7/docs/verification.md)、[2.1.6](verification-v2.1.6.md)、[2.1.5](verification-v2.1.5.md)、[2.1.4](verification-v2.1.4.md)、[2.1.2](verification-v2.1.2.md)。
