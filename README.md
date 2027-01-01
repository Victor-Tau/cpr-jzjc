> [!IMPORTANT]
> **提示：**
> 
> **[v3.9.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v3.9.0)** 仅适配 CPR 3.72.0-rc.2。CPR 3.70.0 RC4、正式版和 3.70.1 RC 请使用 [v3.8.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v3.8.0)。
> 
> **26/12/15：** 降智号目前均路由到 **`gpt-5.6-luna`** 模型，代号为 `gpt-x-xx-degrade2-luna-1p-codexswic-ev3`。降智账号指纹检测结果一定为 **`5.6luna`**，模型信号非常强烈。

# CPR 账号降智检测

[![Release](https://img.shields.io/github/v/release/Victor-Tau/cpr-jzjc)](https://github.com/Victor-Tau/cpr-jzjc/releases/latest)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![CPR 3.72.0-rc.2](https://img.shields.io/badge/CPR-3.72.0--rc.2-2563eb.svg)](https://github.com/zyycn/codex-proxy-rs/releases/tag/v3.72.0-rc.2)

在 **Codex Proxy RS（CPR）** 管理页面中，批量检测账户的模型输出、查看指纹匹配结果，并按自定义规则执行复测、定时检查和账户处理。项目支持 [lm-detector](https://github.com/Ikaleio/lm-detector) 数字指纹检测、音频输入能力检测和主动 `top_p` 检测。


## 功能

| 功能 | 说明 |
| --- | --- |
| 单号与批量检测 | 支持 OpenAI 账户，按订阅、状态、排班、分组、关键词和检测结果筛选。并行上限 1–16，可启用自适应并发和过载退避 |
| 失败处理 | 每轮失败后重试 0–99 次；认证、Key 权限或模型参数拒绝后，可选择停止账户调度或保留调度等待下次自动检测 |
| 降智检测与复检 | 指纹、音频和 `top_p` 可单独或组合启用，支持调整执行顺序和指定复检方法 |
| 检测进程 | 手动、被动、日志和定时共用检测请求、降智检测及降智处理。同一账户已有任务时跳过重复触发 |
| 定时检查 | 同时启用多个计划，按 CPR 分组、订阅等筛选或指定账户，分别设置周期和优先级，使用统一的检测前移组和未降智自动移回设置 |
| [被动检测](docs/usage.md#被动检测) | 独立筛选订阅和分组，按上游模型配置 HTTP Safety Buffering、HTTP 和 WebSocket 的 `top_p`。命中后按检测进程设置主动复测 |
| 请求观测 | 按账户查看最近一次有效请求的上游模型、协议、采样值和安全缓冲信号，支持状态筛选与搜索 |
| 请求日志触发 | 匹配 HTTP 状态码或上游错误码，按订阅、分组和冷却规则自动排队检测 |
| 历史保留 | 按账户保留最近 N 条检测记录（默认 10，可设 1–100），列表展示最近 10 次检测趋势 |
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
| 插件版本 | **3.9.0** |
| CPR 宿主 | **3.72.0-rc.2**（RPC v9、scheduler v6） |
| 平台 | **Linux x86_64 或 ARM64，glibc 2.36+** |
| 运行模式 | `trustedProcess` |
| 评分内核 | lm-detector Rust 原生实现，内置参考库与检测器，无需 Python 或额外服务 |

其他宿主版本请查看 [版本兼容表](CHANGELOG.md#宿主兼容性)，下载对应插件版本。

### 更新现有实例

上传对应架构的插件包，更新现有实例并重新启用，即可保留配置、计划、历史和指纹库。检测请求计入所选计量 Key 的用量。

- **[3.9.0](docs/releases/v3.9.0.md)** 支持 RPC 分片和实时队列感知，新增计量 Key 权限预检，收紧请求失败后的账户停用条件。
- **[3.8.0](docs/releases/v3.8.0.md)** 支持 CPR 3.70.1 RC，优化账户加载、排班筛选和批量任务管理，检测队列移至账户列表上方。
- **[3.7.2](docs/releases/v3.7.2.md)** 适配 CPR 3.70.0 正式版的 RPC v9。

完整版本记录见 [CHANGELOG](CHANGELOG.md)。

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
