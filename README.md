> [!IMPORTANT]
> **提示：**
> 
> **v3.7.1** 适配 CPR 3.70.0-rc.3。若启用时提示「middleware v6 不在宿主支持范围内」，请上传新版安装包并更新现有实例。RC1、RC2 请继续使用 [v3.7.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v3.7.0)。
> 
> **26/12/15：** 降智号目前均路由到 **`gpt-5.6-luna`** 模型，代号为 `gpt-x-xx-degrade2-luna-1p-codexswic-ev3`。降智账号指纹检测结果一定为 **`5.6luna`**，模型信号非常强烈。

# CPR 账号降智检测

[![Release](https://img.shields.io/github/v/release/Victor-Tau/cpr-jzjc)](https://github.com/Victor-Tau/cpr-jzjc/releases/latest)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![CPR 3.70.0 RC3 至正式版](https://img.shields.io/badge/CPR-3.70.0--rc.3_to_3.70.0-2563eb.svg)](https://github.com/zyycn/codex-proxy-rs/releases)

在 **Codex Proxy RS（CPR）** 管理页面中，批量检测账户的模型输出、查看指纹匹配结果，并按自定义规则执行复测、定时检查和账户处理。项目支持 [lm-detector](https://github.com/Ikaleio/lm-detector) 数字指纹检测、音频输入能力检测和主动 `top_p` 检测。


## 功能

| 功能 | 说明 |
| --- | --- |
| 单号与批量检测 | 支持 OpenAI 账户，按订阅、状态、分组、关键词和检测结果筛选；并行数可设为 1–16 |
| 失败处理 | 每轮失败后重试 0–99 次；认证、Key 权限或模型参数拒绝后，可选择停止账户调度或保留调度等待下次自动检测 |
| 降智检测与复检 | 指纹、音频和 `top_p` 可单独或组合启用，支持调整执行顺序和指定复检方法 |
| 检测进程 | 手动、被动、日志和定时共用检测请求、降智检测及降智处理。同一账户已有任务时跳过重复触发 |
| 定时检查 | 同时启用多个计划，按 CPR 分组、订阅等筛选或指定账户，分别设置周期和优先级，使用统一的检测前移组和未降智自动移回设置 |
| [被动检测](docs/usage.md#被动检测) | 独立筛选订阅和分组，按上游模型配置 HTTP Safety Buffering、HTTP 和 WebSocket 的 `top_p`。命中后按检测进程设置主动复测 |
| 请求观测 | 按账户查看最近一次有效请求的上游模型、协议、采样值和安全缓冲信号，支持状态筛选与搜索 |
| 请求日志触发 | 匹配 HTTP 状态码或上游错误码，按订阅、分组和冷却规则自动排队检测 |
| 历史保留 | 按账户保留最近 N 条检测记录（默认 10，可设 1–100） |
| 检测报告 | 查看每轮候选模型置信度或排名分、家族概率、请求记录、配置快照与指纹库版本 |
| 账户处理 | 确认降智后可自动关闭调度、移入指定分组。支持单个或批量移组，手动或未降智后自动[移回原分组或指定的正常分组](docs/usage.md#检测前后移组) |
| 指纹库更新 | 检查并应用上游指纹库，支持回退上一版本和恢复内置库 |
| 配置备份 | 导出、校验和导入 JSON 配置；更新现有实例时保留配置及历史 |

## 界面预览

以下截图使用模拟账户和模型响应，展示插件交互与报告形式。

![账户检测：筛选、批量选择、定时状态与检测结果](docs/screenshots/accounts.png)

<details>
<summary>查看请求观测与检测报告</summary>

![请求观测与信号详情](docs/screenshots/requests.png)

![检测报告：每轮候选模型概率与请求记录](docs/screenshots/report.png)

</details>

## 安装与升级

### 环境要求

| 项目 | 当前构建版本要求 |
| --- | --- |
| 插件版本 | **3.7.1** |
| CPR 宿主 | **3.70.0-rc.3 至 3.70.0**（正式版待实机验证）。RC1、RC2 请使用 [v3.7.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v3.7.0)，3.69 请使用 [v3.3.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v3.3.0) |
| 平台 | **Linux x86_64 或 ARM64，glibc 2.36+** |
| 运行模式 | `trustedProcess` |
| 评分内核 | lm-detector Rust 原生实现，内置参考库与检测器，无需 Python 或额外服务 |

其他宿主版本请查看 [版本兼容表](CHANGELOG.md#宿主兼容性)，下载对应插件版本。

> [!WARNING]
> 若 CPR 提示中间件版本不兼容，请使用与宿主匹配的安装包，避免强制启用。旧宿主强制加载 v3.7.1 时，即使被动检测已关闭，普通模型请求也可能在发往上游前返回 502。若升级后出现 `Upstream protocol handling failed.`，且请求记录为 `NotSent`、尝试次数为 0，请先停用该插件实例，用相同请求验证恢复情况，再核对宿主和插件版本。

### 首次安装

1. 从 [Releases](https://github.com/Victor-Tau/cpr-jzjc/releases/latest) 下载匹配宿主架构的安装包。x86_64 选择 `x86_64-unknown-linux-gnu.tar.gz`，ARM64 选择 `aarch64-unknown-linux-gnu.tar.gz`，可同时下载对应的 `.sha256` 校验文件。
2. 在 CPR 中打开「插件管理 → 安装插件 → 上传包」，上传下载的安装包并启用。
3. 打开「账号降智检测 → 参数配置」，在「检测请求」选择已有计量 Key，在「降智检测」勾选初检方法，核对指纹检测模型及判定规则，点击「保存全部参数」。
4. 回到「账户检测」，先选择一个账户执行检测，在报告中查看结果，再按需启用批量检测或定时检查。

下载的是 Release 附件中的插件安装包；GitHub 自动生成的 `Source code` 归档用于源码开发。


检测请求由宿主绑定到账户 ID，沿用该账户的代理，并计入所选 Key 的用量。Key 的账户分组和模型权限由宿主校验，插件页面只读取 Key ID 和名称。

评分在插件进程内完成，首次使用时解码参考库，后续任务可复用已解码的检测器。

### 更新现有实例

**[3.7.1 变更说明](docs/releases/v3.7.1.md)** · CPR 3.70.0-rc.3 要求 `middleware v7`。请更新原实例后再启用，保留已有配置、计划、历史和指纹库。

**[3.7.0 变更说明](docs/releases/v3.7.0.md)** · 在「降智处理 → 移回目标」设置单个和批量移回按钮。手动移回默认使用正常分组。如需恢复各账户的原分组，请选择「移回原分组」并保存。自动移回沿用已有设置。

**[3.6.0 变更说明](docs/releases/v3.6.0.md)** · 在「降智检测」单独设置指纹模型，在「降智处理」选择未降智后移回原分组或指定正常分组。升级沿用原有移回方式，升级前已移出的账户无法补录原分组。

**[3.5.1 变更说明](docs/releases/v3.5.1.md)** · 修复独立搜索误触发主动复测的问题。「请求观测」按账户统计有效请求，升级后从零开始累计。

**[3.5.0 变更说明](docs/releases/v3.5.0.md)** · 「请求观测」移至「检测历史」右侧，支持按命中状态筛选。自动触发卡片直接显示最近触发时间、账号和命中字段。弹窗在 CPR 当前可见区域居中。

**[3.4.0 变更说明](docs/releases/v3.4.0.md)** · 四种触发方式共用[检测前后移组](docs/usage.md#检测前后移组)。升级后保留旧待测试分组，自动移入与自动移回先关闭。核对后可在「检测进程 → 降智处理」启用。冷却时间移至「检测请求」，手动确认窗口移至「触发方式 → 手动触发」。

**[3.3.0 变更说明](docs/releases/v3.3.0.md)** · 旧计划改用全局检测参数。升级前建议导出旧配置，升级后请核对「检测进程 → 降智处理」中的自动移组、降智目标及正常分组。

**[3.2.1 变更说明](docs/releases/v3.2.1.md)** · 恢复主动 `top_p` 检测，支持单独使用、组合排序和指定复检。已有被动检测规则继续生效，升级后按需手动选择主动方法。

**[3.2.0 变更说明](docs/releases/v3.2.0.md)** · 被动检测新增「使用说明」和默认降智检测矩阵。已移除旧版独立 WS 触发，原有按模型配置的 WS 规则继续生效。

**[3.1.0 变更说明](docs/releases/v3.1.0.md)** · 被动命中只排队主动检测，旧的被动调度限制失效。升级后请检查计量 Key、账户范围、模型规则和 CPR 事件绑定，再启用被动触发。

**[3.0.0 变更说明](docs/releases/v3.0.0.md)** · `top_p` 移至被动检测。请先备份配置，升级后检查 CPR 中间件与事件绑定，并核对因旧版主动 `top_p` 而暂停的计划和触发规则。

**[2.7.0 变更说明](docs/releases/v2.7.0.md)** · 新增 top_p 检测、多方法排序和确认降智前的独立复检。

**[2.6.4 变更说明](docs/releases/v2.6.4.md)** · 适配 CPR 3.69.0-rc.4，清单允许升级至 3.70.0 正式版。

**[2.6.2 变更说明](docs/releases/v2.6.2.md)** · 适配 CPR 3.69.0 版本线，优化队列、提示和账户分组的显示。

**[2.6.1 变更说明](docs/releases/v2.6.1.md)** · 优化账户列表与概览卡片，检测来源单行显示，确认降智更醒目。

[2.4.0](docs/releases/v2.4.0.md) 重新设计管理页面的视觉与动效，功能和数据格式与 2.3.0 一致。

[2.3.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.3.0) 新增独立定时计划和可选的自动移回，在线指纹库每份容量扩至 16 MiB。升级保留原计划、当前库和历史。按组配置每小时巡检和每日复测的方法见[自动定时](docs/usage.md#自动定时)。详见[发行说明](docs/releases/v2.3.0.md)。

[2.2.1](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.2.1) 支持批量移组。选择至少两个账户后，可在「刷新账户」左侧点击「全部移回正常」或「全部移入降智」。曾安装过旧版 `2.2.0` 的用户可直接更新至本版，无需删除旧安装包或插件实例。详见[发行说明](docs/releases/v2.2.1.md)。

[2.2.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.2.0) 新增音频检测。更新现有实例后默认保留指纹检测，可在「判定与复测」中切换。详见[发行说明](docs/releases/v2.2.0.md)。

[2.1.21](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.1.21) 适配 CPR 3.68.0 正式版和 `3.68.0-rc.N`，仅提供 Linux x86_64 安装包。管理接口单次请求超时延长至 15 秒，超时提示会显示 HTTP 状态码。详见[发行说明](docs/releases/v2.1.21.md)。

[2.1.20](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.1.20) 适配 CPR 3.67.0 正式版和 `3.67.0-rc.N`，提供 Linux x86_64 和 ARM64 安装包。详见[发行说明](docs/releases/v2.1.20.md)。

[2.1.19](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.1.19) 支持日志触发检测未降智后自动移回正常分组（默认关闭）。账户列表支持表头排序和订阅配色，参数配置改为单卡片切换。详见[发行说明](docs/releases/v2.1.19.md)。

[2.1.18](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.1.18) 新增日志触发检测前移组，默认关闭。参数页可按分区导航，手机上可直接查看检测结果和操作账户。详见[发行说明](docs/releases/v2.1.18.md)。

[2.1.17](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.1.17) 支持提交后立即请求检测、连续采样和到期重试。详见[发行说明](docs/releases/v2.1.17.md)和[候选版调度验证](docs/verification-dispatch.md)。

[2.1.16](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.1.16) 基于 2.1.15 适配 CPR 3.66.0 RC，清单也接受 3.66.0 正式版。检测逻辑和配置结构与 2.1.15 相同。

从 2.1.15 升级时，在宿主插件管理中上传对应架构的安装包，更新并切换**现有插件实例**即可保留配置、计划、检测历史和指纹库。若原实例使用过更高版本，请先查看[切换说明](docs/releases/v2.1.16.md)。

[2.1.15](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.1.15) 支持为请求日志触发和定时检测分别多选订阅类型与分组，升级时保留原有定时分组。

[2.1.14](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.1.14) 为 CPR 3.64.1 的 `rc.N` 预留兼容范围；宿主自身的启动确认规则不变。

[2.1.13](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.1.13) 适配 CPR 3.64.0，修复指纹库更新超过存储预算的问题，并新增默认过载错误码。

[2.1.12](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.1.12) 支持 `server_is_overloaded` 等字符串触发码，并在检测等待重试时显示错误码，兼容 CPR 3.54.x 至 3.63.x。

[2.1.11](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.1.11) 新增「移入降智」并在插件内展示检测失败详情，兼容 CPR 3.54.x 至 3.63.x。

[2.1.10](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.1.10) 适配 CPR 3.63.0，兼容范围为 CPR 3.54.x 至 3.63.x。

[2.1.2](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.1.2) 适配 CPR 3.55.3，兼容 CPR 3.54.x 和 3.55.x。

[2.1.1](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.1.1) 适配 CPR 3.54.0。[2.1.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.1.0) 新增「移回正常」与两种降智判定规则，宿主范围不变。[2.0.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.0.0) 将检测内核切换为 lm-detector 并移除 Python 运行时，宿主范围与 1.28.0 相同（CPR 3.53.1）；升级会替换旧指纹库并结束进行中的检测，详见 [发行说明](docs/releases/v2.0.0.md)。[1.28.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.28.0) 适配 CPR 3.53.1；[1.27.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.27.0) 适配 CPR 3.52.2；[1.26.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.26.0) 适配 CPR 3.51.0；[1.25.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.25.0) 适配 CPR 3.49.0；[1.24.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.24.0) 适配 CPR 3.48.0；[1.23.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.23.0) 适配 CPR 3.47.0。同实例升级保留配置、计划、历史和指纹库，x86_64 与 ARM64 分别下载对应安装包。

[1.21.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.21.0) 新增 Linux ARM64（aarch64）安装包，宿主范围与 1.20.0 相同（CPR 3.44.0）。同实例升级保留配置、计划、历史和指纹库；更新时选择与宿主架构一致的安装包。

[1.14.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.14.0) 修复 CPR 3.38.1 下请求日志错误码未触发检测的问题，新增触发冷却，并改进账户页、报告和参数配置界面；宿主范围与 1.13.0 相同。详细变更见 [CHANGELOG](CHANGELOG.md)。

## 如何理解结果

在「参数配置 → 降智检测」中勾选初检方法，默认使用指纹检测。三种方法的模型和判定说明始终可见。[指纹检测模型](docs/usage.md#指纹检测)可手动填写或从计量 Key 的模型目录选择，单独用于复检时也可设置。[音频检测](docs/usage.md#音频检测)向 `gpt-6.3-astra` 发送固定的 10 毫秒 `demo.wav`。完整回复 `NONE` 或明确拒绝音频输入时计入降智确认。完整回复 `AUDIO` 或 `audio_too_short` 判为未命中。此经验规则可能受上游协议和转发方式影响，启用自动处理前建议用指纹检测交叉验证。

[主动 top_p 检测](docs/usage.md#主动-top_p-检测)单独向 `gpt-6.3-astra` 发送文本请求，读取上游返回的采样值。可以单独使用，也可与「被动检测」同时开启。已发布的 3.0.0 至 3.2.0 仅支持被动观察 `top_p`。

以下规则适用于指纹检测。默认请求模型为 `gpt-6.1-sol`，降级模型名单为 `gpt-5.6-luna`，每轮 1 个挑战，低置信度阈值为 20%，降智阈值为 90%，连续确认 1 轮。可根据实际模型目录与检测目标调整这些参数。

| 结果 | 含义 |
| --- | --- |
| 确认降智 | 请求模型经别名映射后不在降级名单内，最高候选命中降级名单，并达到概率阈值（每轮 3 个挑战时）与连续确认轮数 |
| 未降智 | 最高候选达到判定概率阈值，且未触发降智规则 |
| 低置信度 / 证据不足 | 当前回答不足以满足已配置的判定条件；是否复测取决于预算 |
| 检测失败 / 已中断 | 请求、凭据、参数或执行过程出现问题，原因可在报告中查看 |

lm-detector 只在每轮 3 个有效回答时给出校准置信度，它是参考库内的封闭集合概率。每轮 1–2 个挑战时只有排名，不显示置信度：此时最高候选命中降级名单并达到连续确认轮数即判定降智，概率阈值与低置信度复测不生效；回答不像语言模型输出时不给排名，按低置信度复测。库外模型也会被归入现有候选；「降智」表示命中用户配置的规则，不能据此认证实际模型身份或测量智商。

定时检测、自动关闭调度、自动移组和后台检查指纹库更新均默认关闭。开启移组后，目标分组会替换账户原有的全部分组。完整默认值、复测规则和处理行为见 [使用指南](docs/usage.md)。

## 文档与反馈

| 文档 | 内容 |
| --- | --- |
| [使用指南](docs/usage.md) | 参数、复测与超时、自动计划、账户处理、配置备份、指纹库更新及排障 |
| [更新日志](CHANGELOG.md) | 各版本变化、发布日期与宿主兼容范围 |
| [开发与构建](docs/development.md) | 源码结构、开发环境、单核构建、测试与管理接口 |
| [验证记录](docs/verification.md) | 当前发行包的构建和回归结果、验证范围与复现命令 |

欢迎通过 [Issues](https://github.com/Victor-Tau/cpr-jzjc/issues) 反馈问题或提出建议，也欢迎提交 Pull Request。问题报告请附上插件版本、CPR 版本、部署环境、复现步骤与预期/实际结果；检测相关问题可附脱敏后的错误信息、请求耗时与指纹库版本。请移除密钥、账户令牌、代理认证信息和个人数据。

## 开源许可与致谢

本项目采用 [MIT License](LICENSE)。感谢 [lm-detector](https://github.com/Ikaleio/lm-detector) 提供检测方法、参考库与 Rust SDK，感谢 [ModelTrace](https://github.com/xqy2006/ModelTrace) 提供最初的数字指纹方法，以及 [Codex Proxy RS](https://github.com/zyycn/codex-proxy-rs) 提供插件 SDK。

第三方组件遵循各自许可证，原始声明见 [NOTICE](legal/NOTICE.md)、[第三方许可证汇总](legal/THIRD_PARTY.txt) 和 [lm-detector 许可证](vendor/lmfpd/LICENSE)。
