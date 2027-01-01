# 更新日志

本日志整理已公开发行的版本，按版本号倒序排列，日期采用 GitHub Release 的 UTC 发布日期。安装包与完整发行说明见 [Releases](https://github.com/Victor-Tau/cpr-jzjc/releases)，当前用法见 [使用指南](docs/usage.md)。

## 宿主兼容性

不同 CPR 版本的插件协议和 SDK 合同可能不同，请按宿主版本选择安装包。以下范围来自各发行标签的 `plugin.json`，未列出的范围不在已声明支持范围内。

| 插件版本 | CPR 宿主范围 |
| --- | --- |
| 3.9.0 | 3.72.0-rc.2（RPC v9，middleware v7，scheduler v6） |
| 3.8.0 | 3.70.0-rc.4、3.70.0、3.70.1-rc.N（RPC v9，middleware v7） |
| 3.7.2 | >=3.70.0-rc.4、<=3.70.0（RPC v9，middleware v7） |
| 3.7.1 | 清单声明 >=3.70.0-rc.3、<=3.70.0，实际使用 RPC v7，仅适用 RC3 |
| 3.7.0、3.6.0、3.5.1、3.5.0、3.4.0 | 清单声明 >=3.70.0-rc、<=3.70.0，实际使用 middleware v6，仅适用 RC1、RC2 |
| 3.3.0、3.2.1、3.2.0、3.1.0、3.0.0、2.7.0、2.6.4 | 清单声明 >=3.69.0-rc.4、<=3.70.0，实际使用 RPC v7，不支持 3.70.0 正式版 |
| 2.6.3 | >=3.68.0、<=3.69.0 |
| 2.6.2 | >=3.69.0-rc.0、<=3.69.0 |
| 2.6.1 | >=3.68.0-rc.0、<=3.68.0 |
| 2.6.0 | >=3.68.0-rc.0、<=3.68.0 |
| 2.5.0 | >=3.68.0-rc.0、<=3.68.0 |
| 2.4.0 | >=3.68.0-rc.0、<=3.68.0 |
| 2.3.0 | >=3.68.0-rc.0、<=3.68.0 |
| 2.2.1 | >=3.68.0-rc.0、<=3.68.0 |
| 2.2.0 | >=3.68.0-rc.0、<=3.68.0 |
| 2.1.21 | >=3.68.0-rc.0、<=3.68.0（仅 Linux x86_64） |
| 2.1.20 | >=3.67.0-rc.0、<=3.67.0 |
| 2.1.19 | >=3.66.0-rc.0、<=3.66.0（仅 Linux x86_64） |
| 2.1.18 | >=3.66.0-rc.0、<=3.66.0 |
| 2.1.17 | >=3.66.0-rc.0、<=3.66.0 |
| 2.1.16 | >=3.66.0-rc.0、<=3.66.0 |
| 2.1.15 | >=3.54.0、<3.64.1-rc0 |
| 2.1.14 | >=3.54.0、<3.64.1-rc0 |
| 2.1.13 | >=3.54.0、<3.65.0 |
| 2.1.12 | >=3.54.0、<3.64.0 |
| 2.1.11 | >=3.54.0、<3.64.0 |
| 2.1.10 | >=3.54.0、<3.64.0 |
| 2.1.9 | >=3.54.0、<3.63.0 |
| 2.1.8 | >=3.54.0、<3.62.0 |
| 2.1.7 | >=3.54.0、<3.60.0 |
| 2.1.6 | >=3.54.0、<3.58.0 |
| 2.1.5 | >=3.54.0、<3.58.0 |
| 2.1.4 | >=3.54.0、<3.58.0 |
| 2.1.2 | >=3.54.0、<3.56.0 |
| 2.1.1 | >=3.54.0、<3.55.0 |
| 2.1.0 | >=3.53.1、<3.54.0 |
| 2.0.0 | >=3.53.1、<3.54.0 |
| 1.28.0 | >=3.53.1、<3.54.0 |
| 1.27.0 | >=3.52.2、<3.53.0 |
| 1.26.0 | >=3.51.0、<3.52.0 |
| 1.25.0 | >=3.49.0、<3.50.0 |
| 1.24.0 | >=3.48.0、<3.49.0 |
| 1.23.0 | >=3.47.0、<3.48.0 |
| 1.22.0 | >=3.45.1、<3.46.0 |
| 1.21.0 | >=3.44.0、<3.45.0 |
| 1.20.0 | >=3.44.0、<3.45.0 |
| 1.19.0 | >=3.43.0、<3.44.0 |
| 1.18.0 | >=3.42.0、<3.43.0 |
| 1.17.0 | >=3.41.2、<3.42.0 |
| 1.16.0 | >=3.40.0、<3.41.0 |
| 1.15.0 | >=3.39.1、<3.40.0 |
| 1.14.0 | >=3.38.1、<3.39.0 |
| 1.13.0 | >=3.38.1、<3.39.0 |
| 1.12.0 | >=3.37.2、<3.38.0 |
| 1.11.1 | >=3.36.0、<3.37.0 |
| 1.11.0 | >=3.36.0、<3.37.0 |
| 1.10.0 | >=3.35.0、<3.36.0 |
| 1.9.0 | >=3.33.0、<3.34.0 |
| 1.8.0–1.8.2 | >=3.32.0、<3.33.0 |
| 1.7.3 | >=3.31.1、<3.32.0 |
| 1.7.1–1.7.2 | >=3.30.2、<3.31.0 |
| 1.5.1–1.7.0 | >=3.29.7、<3.30.0 |
| 1.3.0–1.5.0 | >=3.29.1、<3.30.0 |

升级时通过宿主更新现有插件实例，可保留兼容 schema 下的配置、计划、历史与指纹库。版本中特有的数据保留变化在对应条目注明。

## [3.9.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v3.9.0)

- 固定 CPR 3.72.0-rc.2 官方 SDK 和 CLI。scheduler v6 继续委托宿主，RPC v9 自动协商请求分片。
- 状态、账户、Key、模型流和 HTTP 改用类型化接口。打包前执行官方静态检查。
- 自适应并发增加实时队列快照，每次主动请求前核验计量 Key 对目标账户的授权。
- 区分账户凭据、Key、策略、额度和队列错误。旧版含糊拒绝记录不会继续触发停用。

[详细说明](docs/releases/v3.9.0.md)

## [3.8.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v3.8.0)

- 保留 CPR 3.70.0 RC4 和正式版兼容性，支持 3.70.1 的数字 RC 版本，沿用 RPC v9 和 middleware v7。
- 成功提示显示 1.5 秒。检测队列和各来源停止按钮移至检测结果筛选与刷新账户之间。
- 账户按页加载，超时后缩小分页并支持继续加载。重新打开页面可复用 30 秒内的完整快照。
- 支持 CPR 排班筛选。手动、定时、被动和日志触发跳过非当班、班次额度达限账户。
- 新增可选的自适应并发与过载退避。批量入队预留记录和字节容量，分批保存并恢复中断写入。清理中断后可重新核对索引。
- 检测进度按任务增量更新。账户列表支持查看最近十次检测趋势，复检期间保留上次明确结论。
- 使用 lmfpd 0.4.0 离线评分，按内置指纹库的重排版本校准三份有效样本的结果。补充与现有 84 模型数据匹配的上游一致性用例。
- 感谢 [manyou116/cpr-jzjc](https://github.com/manyou116/cpr-jzjc/tree/9a0ed22) 提供分页、调度、历史展示及评分验证等方面的实现参考。

[详细说明](docs/releases/v3.8.0.md)

## [3.7.2](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v3.7.2)

- 使用 CPR 3.70.0 正式版 SDK 和打包器升级至 RPC v9，支持正式版与 RC4。
- 适配音频检测的二进制错误响应、被动检测的请求头编码与流式分片。升级现有实例可保留配置、计划、历史和指纹库。

[详细说明](docs/releases/v3.7.2.md)

## [3.7.1](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v3.7.1)

- 适配 CPR 3.70.0-rc.3 的 `middleware v7`，修复旧版中间件无法启用的问题。换号后被动检测仍按本次请求实际使用的账户记录。

[详细说明](docs/releases/v3.7.1.md)

## [3.7.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v3.7.0)

- 「降智处理」按用途分区。单个和批量手动移回共用一个目标，可独立于自动移回选择正常分组或原分组。
- 保留首次移入待测试组或降智组前的原分组。修复历史账户在两组之间切换时误记原分组的问题，批量移组后逐个核验账户位置。
- 「降智检测」支持点击整张方法卡片。指纹检测参数和通用设置可分别折叠，保存后保留展开状态。

[详细说明](docs/releases/v3.7.0.md)

## [3.6.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v3.6.0)

- 支持单个、批量及未降智后自动移回各账户的原分组，保留多分组和未分组状态。默认沿用指定正常分组。
- 「降智检测」同时展示三种方法的设置，指纹模型可独立指定。初检方法、执行顺序和复检方法分别设置。
- 模型请求进行时可加载和保存配置。调整历史保留条数时，等请求结束后再清理过期记录。

[详细说明](docs/releases/v3.6.0.md)

## [3.5.1](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v3.5.1)

- 修复独立搜索因缺少 Safety Buffering 误触发复测的问题。被动检测仅处理 CPR 标记为 `generate` 的请求。
- 「请求观测」新增按账户累计的总数、正常数和异常数。计数随观测保存，清除该账户的观测时归零。

[详细说明](docs/releases/v3.5.1.md)

## [3.5.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v3.5.0)

- 新增「请求观测」页，支持按状态筛选、搜索、分页、展开详情和清除观测。
- 自动触发卡片显示最近触发时间、累计次数、账号和命中字段。精简参数配置说明。
- 六个弹窗统一按当前可见区域居中，关闭时保持滚动位置。

[详细说明](docs/releases/v3.5.0.md)

## [3.4.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v3.4.0)

- 支持 CPR 3.70.0 RC 至 3.70.0 正式版。四种检测共用待测试组和自动移回设置，升级时保留旧待测试组并关闭这两项自动操作。
- 新增「手动触发」，冷却时间移至「检测请求」。精简自动触发卡片和被动检测页，分项显示检测报告中的监测信息。

[详细说明](docs/releases/v3.4.0.md)

## [3.3.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v3.3.0)

- 手动、被动、日志和定时共用检测进程。同一账户已有任务时跳过重复触发，仅被动和日志共用冷却。
- 参数配置改为三个主栏目和二级菜单。旧计划改用全局检测参数，升级后提示核对自动移组和正常分组。

[详细说明](docs/releases/v3.3.0.md)

## [3.2.1](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v3.2.1)

- 恢复「降智检测」中的主动 `top_p` 选项，支持单独检测、与指纹和音频组合排序，以及确认降智前的独立复检。
- 定时计划可独立选择 `top_p`。已有被动规则保持不变，升级时不会自动恢复已暂停的触发规则或计划。

[详细说明](docs/releases/v3.2.1.md)

## [3.2.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v3.2.0)

- 被动检测开关左侧新增橘色「使用说明」按钮，提供 CPR 设置步骤和 Astra、Sol 默认降智检测矩阵。
- 简化安全缓冲和采样值设置，解释 WS 观测只看 `top_p` 的原因，优化窄屏布局。
- 移除独立的旧版 WebSocket 日志触发。升级及导入备份时忽略旧开关和连续命中次数，保留按模型配置的 HTTP 和 WS 规则。

[详细说明](docs/releases/v3.2.0.md)

## [3.1.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v3.1.0)

- 被动检测支持独立筛选订阅类型和分组，按上游模型配置 HTTP Safety Buffering、HTTP 和 WebSocket 的 `top_p`。
- 取消被动检测的连续降智阈值和调度限制。命中只排队主动检测，检测前不移组，与日志触发共用冷却。
- 账户观测列表支持内部滚动、搜索和展开详情。新增独立的被动触发队列和来源标识。
- 新安装和从 3.0.0 升级时默认关闭被动触发，旧观测保留且不重放。

[详细说明](docs/releases/v3.1.0.md)

## [3.0.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v3.0.0)

- 新增被动检测，支持综合判定或仅识别 Astra 的 `top_p`，可按连续命中次数限制普通文本调度。
- 主动检测保留指纹和音频。音频固定使用 10 毫秒的 `demo.wav`，完整回复 `NONE` 计入降智确认。
- 旧版主动 `top_p` 移至被动检测，涉及该方法的自动任务暂停，升级后请核对处理规则和宿主绑定。

[详细说明](docs/releases/v3.0.0.md)

## [2.7.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.7.0)

- 新增 top_p 检测，从 Astra 上游响应读取并记录采样参数。
- 支持按配置顺序执行多种检测方法，并指定确认降智前的复检方法。
- 检测报告显示每种方法的结果和独立复检记录。升级后保留原先启用的检测方法。

[详细说明](docs/releases/v2.7.0.md)

## [2.6.4](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.6.4)

- 适配 CPR 3.69.0-rc.4，清单接受 3.70.0 正式版。

[详细说明](docs/releases/v2.6.4.md)

## [2.6.2](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.6.2)

- 宿主清单适配 CPR 3.69.0 和 3.69.0-rc.N。
- 移除管理页顶部的指纹检测说明。操作提示在顶部居中弹出，队列状态移到列表下方。
- 账户分组横向排列，降智目标组用红色标记，待测试组用黄色标记。

[详细说明](docs/releases/v2.6.2.md)

## [2.6.1](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.6.1)

- 优化账户列表：检测来源单行显示，调整列宽，去除重复的账户名称，弱化不可用的操作。
- 优化概览卡片：突出确认降智数量，始终显示日志触发最近命中的时间；页面背景跟随宿主主题。

[详细说明](docs/releases/v2.6.1.md)

## [2.6.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.6.0)

- 「正常分组」支持下拉多选（[#27](https://github.com/Victor-Tau/cpr-jzjc/issues/27)）。手动、批量和自动移回时，账户同时加入所选的全部分组。

[详细说明](docs/releases/v2.6.0.md)

## [2.5.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.5.0)

- 修复列表较长时弹窗出现在整个列表中间、超出屏幕的问题，弹窗和操作提示现在显示在当前屏幕内。
- 检测确认窗口新增「不再弹出」，可在「参数配置 → 检测请求」重新开启。

[详细说明](docs/releases/v2.5.0.md)

## [2.4.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.4.0)

- 重新设计账户检测、参数配置、检测历史和检测报告的视觉与动效，支持减少动态效果与降低透明度。
- 操作结果改为浮动提示，加载状态显示在触发操作的按钮上，空列表提供清除筛选或重新读取。

[详细说明](docs/releases/v2.4.0.md)

## [2.3.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.3.0)

- [#25](https://github.com/Victor-Tau/cpr-jzjc/issues/25) 支持多计划、独立检测与处理参数、分组复测后可选自动移回和按计划查看历史。
- [#26](https://github.com/Victor-Tau/cpr-jzjc/issues/26) 在线指纹库单份预算扩大至 16 MiB，增加独立写入空间和回读校验。内置库更新至 `fcb574e118f6`，包含 84 个候选模型。

[详细说明](docs/releases/v2.3.0.md)

## [2.2.1](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.2.1)

- 账户页多选后，在「刷新账户」左侧显示「全部移回正常」和「全部移入降智」。
- 支持跨页选择、移组前确认、自动跳过处理中账户和移组后校验，保留原调度状态。
- 安装过同版本不同内容的旧版 `2.2.0` 时，可直接升级至 `2.2.1`，避免安装包版本冲突。

[详细说明](docs/releases/v2.2.1.md)

## [2.2.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.2.0)

- 在「判定与复测」中新增红色检查方法切换按钮，默认保留指纹检测。
- 音频检测向 `gpt-6.3-astra` 发送内置的 10 ms WAV，支持连续确认、失败重试和逐轮报告。仅有通用参数错误时不会判定降智。
- 支持 CPR 3.68.0 正式版和 `3.68.0-rc.N`，提供 Linux x86_64 和 ARM64 安装包。

[详细说明](docs/releases/v2.2.0.md)

## [2.1.21](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.1.21)

- 使用 CPR 3.68.0-rc.1 SDK 和打包工具，支持 3.68.0 正式版和 `3.68.0-rc.N`，仅提供 Linux x86_64 安装包。
- 管理接口单次请求超时从 5 秒延长至 15 秒，HTTP 408 和 504 会明确提示超时。

[详细说明](docs/releases/v2.1.21.md)

## [2.1.20](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.1.20)

- 使用 CPR 3.67.0 的插件 SDK 和打包工具，支持 3.67.0 正式版和 `3.67.0-rc.N`。
- 提供 Linux x86_64 和 ARM64 安装包。

[详细说明](docs/releases/v2.1.20.md)

## [2.1.19](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.1.19)

- 日志触发检测明确判定未降智后，可自动移回指定的正常分组，默认关闭。
- 账户列表支持排序和 CPR 订阅配色，参数配置按分区显示单张卡片。
- 本次仅发布 Linux x86_64 安装包。

[详细说明](docs/releases/v2.1.19.md)

## [2.1.18](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.1.18)

- 日志触发任务可先将账户移入待测试分组，校验成功后再检测。默认关闭。
- 优化账户概览、检测历史和移动端布局，参数配置新增分区导航。

[详细说明](docs/releases/v2.1.18.md)

## [2.1.17](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.1.17)

- 手动提交后立即请求执行，预算充足时连续采样并按间隔重试，批量检测自动补充空闲并发位置。
- 兼容旧版配置及缺少评分的历史记录。

[详细说明](docs/releases/v2.1.17.md)

## [2.1.16](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.1.16)

- 基于 2.1.15 更新 CPR 宿主范围，支持 3.66.0 RC 并预留 3.66.0 正式版。
- 插件 SDK 和打包工具固定到 v3.66.0-rc.1，模型指纹检测、计划和配置结构保持不变。

[详细说明](docs/releases/v2.1.16.md) · [验证记录](docs/verification.md)

## [2.1.15](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.1.15)

- 请求日志触发新增订阅类型和分组多选，可独立于定时计划配置。
- 自动定时检测支持多选分组，可同时选择「未分组」和普通分组。升级保留旧版单分组配置，仅转换格式或调整选项顺序不改变下次执行时间。

[详细说明](docs/releases/v2.1.15.md)

## [2.1.14](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.1.14)

- 清单接受 CPR 3.64.1 的 `rc.N`，不要求每个 RC 单独发包；其他版本线的 RC 不自动纳入。宿主自身的启动确认规则不变。
- 增加 Rust SemVer 的清单匹配回归测试。

[详细说明](docs/releases/v2.1.14.md)

## [2.1.13](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.1.13) — 2026-12-12

- 适配 CPR 3.64.0，插件 SDK 和打包工具同步到 CPR v3.64.0。
- 修复 [#20](https://github.com/Victor-Tau/cpr-jzjc/issues/20) 的指纹库存储预算问题，支持每库最多 43 块，超限更新保留回退库。
- 新实例和默认规则监听 `server_is_overloaded`，升级保留已保存的触发设置。

[详细说明](docs/releases/v2.1.13.md) · [验证记录](https://github.com/Victor-Tau/cpr-jzjc/blob/v2.1.13/docs/verification.md)

## [2.1.12](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.1.12) — 2026-12-11

- 请求日志触发支持混填 HTTP 状态码和 `server_is_overloaded` 等上游错误码。WebSocket 失败只有字符串错误码也可触发检测。
- 检测进入等待重试后，账户列表、检测历史和报告会显示已取得的错误码。

[详细说明](docs/releases/v2.1.12.md) · [验证记录](https://github.com/Victor-Tau/cpr-jzjc/blob/v2.1.12/docs/verification.md)

## [2.1.11](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.1.11) — 2026-12-11

- 账户操作新增「移入降智」。手动移入使用降智目标分组，可独立于自动移组使用。
- 账户检测与检测历史显示错误码，报告的请求记录显示失败分类、错误信息和宿主提供的上游重试等待时间。

[详细说明](docs/releases/v2.1.11.md) · [验证记录](https://github.com/Victor-Tau/cpr-jzjc/blob/v2.1.11/docs/verification.md)

## [2.1.10](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.1.10) — 2026-12-08

- 适配 CPR 3.63.0，清单范围扩展为 `>=3.54.0,<3.64.0`，插件 SDK 和官方打包工具同步到 CPR v3.63.0。
- 同实例升级保留配置、计划、检测历史和指纹库。

[详细说明](docs/releases/v2.1.10.md) · [验证记录](https://github.com/Victor-Tau/cpr-jzjc/blob/v2.1.10/docs/verification.md)

## [2.1.9](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.1.9) — 2026-12-05

- 适配 CPR 3.62.0，清单范围扩展为 `>=3.54.0,<3.63.0`，插件 SDK 和官方打包工具同步到 CPR v3.62.0。
- 同实例升级保留配置、计划、检测历史和指纹库。

[详细说明](docs/releases/v2.1.9.md) · [验证记录](https://github.com/Victor-Tau/cpr-jzjc/blob/v2.1.9/docs/verification.md)

## [2.1.8](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.1.8) — 2026-12-03

- 适配 CPR 3.61.0，清单范围扩展为 `>=3.54.0,<3.62.0`，插件 SDK 和官方打包工具同步到 CPR v3.61.0。
- 同实例升级保留配置、计划、检测历史和指纹库。

[详细说明](docs/releases/v2.1.8.md) · [验证记录](https://github.com/Victor-Tau/cpr-jzjc/blob/v2.1.8/docs/verification.md)

## [2.1.7](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.1.7) — 2026-11-28

- 适配 CPR 3.59.0，清单范围扩展为 `>=3.54.0,<3.60.0`，插件 SDK 和官方打包工具同步到 CPR v3.59.0。
- 同实例升级保留配置、计划、检测历史和指纹库。

[详细说明](docs/releases/v2.1.7.md) · [验证记录](https://github.com/Victor-Tau/cpr-jzjc/blob/v2.1.7/docs/verification.md)

## [2.1.6](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.1.6) — 2026-11-28

- 适配 CPR 3.57.2，兼容范围为 `>=3.54.0,<3.58.0`，SDK 和官方打包工具同步到 CPR v3.57.2。
- 复用此前 3.56.x 和 3.57.x 的适配改动，通过 GitHub Actions 构建 Linux x86_64 和 ARM64 安装包及 SHA-256 校验文件。同实例升级保留配置、计划、检测历史和指纹库。

[详细说明](docs/releases/v2.1.6.md) · [验证记录](docs/verification-v2.1.6.md)

## [2.1.5](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.1.5) — 待发布

- 适配 CPR 3.57.1，宿主范围为 `>=3.54.0,<3.58.0`。CPR 3.57.1 的插件 SDK 和官方打包工具与 3.57.0 一致，继续使用现有依赖提交。
- 提供 Linux x86_64 和 ARM64 安装包及 SHA-256 校验文件。同实例升级保留配置、计划、检测历史和指纹库。

[详细说明](docs/releases/v2.1.5.md) · [验证记录](docs/verification-v2.1.5.md)

## [2.1.4](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.1.4) — 待发布

- 适配 CPR 3.57.0，兼容范围为 `>=3.54.0,<3.58.0`。SDK 和官方打包工具同步到 CPR v3.57.0。
- 检测继续使用 OpenAI 原生 Responses。插件配置仍由插件实例保存，升级时沿用现有实例。

[详细说明](docs/releases/v2.1.4.md) · [验证记录](docs/verification-v2.1.4.md)

## [2.1.2](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.1.2) — 2026-11-26

- 适配 CPR 3.55.3，兼容范围为 `>=3.54.0,<3.56.0`。SDK 和官方打包工具同步到 CPR v3.55.3。
- 提供 Linux x86_64 和 ARM64 安装包及 SHA-256 校验文件。同实例升级保留配置、计划、检测历史和指纹库。

[详细说明](docs/releases/v2.1.2.md) · [验证记录](docs/verification-v2.1.2.md)

## [2.1.1](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.1.1) — 2026-11-20

- 适配 CPR 3.54.0（宿主范围 `>=3.54.0,<3.55.0`），SDK 与官方打包工具固定至提交 `a770419818117098c43919a5c6553cc7023ecf71`；x86_64 与 ARM64 安装包同步发布。
- 对照 CPR v3.53.1 与 v3.54.0 官方源码，SDK 仅调整运行设置合同与 Fast 档位（新增 `ultrafast`），插件未使用这些接口；manifest v2、RPC v7、管理能力 v2、维护能力 v1 无变化，无需修改业务代码。
- 同实例升级保留配置、计划、检测历史和指纹库。

[详细说明](docs/releases/v2.1.1.md) · [验证记录](docs/verification-v2.1.1.md)

## [2.1.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.1.0) — 2026-11-20

- 新增「移回正常」按钮（位于「检测」右侧）与「正常分组」配置：把账户移入正常分组，不改变调度状态。
- 降智判定规则可二选一：出现降级模型（默认）或与目标模型不匹配。
- 同实例升级保留配置、计划、检测历史和指纹库；旧配置沿用原判定规则。

[详细说明](docs/releases/v2.1.0.md) · [验证记录](docs/verification-v2.1.0.md)

## [2.0.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v2.0.0) — 2026-11-20

- 检测内核由 ModelTrace 切换为 lm-detector：评分采用其官方 Rust SDK，检测逻辑与上游一致；内置 75 个模型的参考库。
- 移除 Python/NumPy 运行时，评分改为插件进程内执行，首次解码约 30 ms、每轮毫秒级；安装包不再包含运行时归档。
- 新增「每轮挑战数」（1–3，默认 1）：3 个回答时有校准置信度；1–2 个时只给排名，按最高候选与连续确认轮数判定。
- 指纹库在线更新改用 lm-detector 官方数据源及 npm 镜像，校验检测器摘要并做离线评分自检。
- 升级时删除 ModelTrace 旧指纹库并切换到内置库，移除新库中不存在的降级模型与别名，结束进行中的检测；配置、计划和历史报告保留。

[详细说明](docs/releases/v2.0.0.md) · [验证记录](docs/verification-v2.0.0.md)

## [1.28.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.28.0) — 2026-11-19

- 适配 CPR 3.53.1（宿主范围 `>=3.53.1,<3.54.0`），SDK 与官方打包工具固定至提交 `188a6817d141a8d9a1a0bceead4f07477d35276e`；x86_64 与 ARM64 安装包同步发布。
- 对照 CPR v3.52.2 与 v3.53.1 官方源码，插件 SDK 代码、打包器、manifest v2、RPC v7、管理能力 v2、维护能力 v1 均无变化（仅文档调整），无需调整插件业务代码。
- 同实例升级保留配置、计划、检测历史和指纹库。

[详细说明](docs/releases/v1.28.0.md) · [验证记录](docs/verification-v1.28.0.md)

## [1.27.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.27.0) — 2026-11-19

- 适配 CPR 3.52.2（宿主范围 `>=3.52.2,<3.53.0`），SDK 与官方打包工具固定至提交 `3d834c9e93f6b831d21dbdaead1b7d63a0e03470`；x86_64 与 ARM64 安装包同步发布。
- 对照 CPR v3.51.0 与 v3.52.2 官方源码，插件 SDK、打包器、manifest v2、RPC v7、管理能力 v2、维护能力 v1 均无变化，无需调整插件业务代码。
- 同实例升级保留配置、计划、检测历史和指纹库。

[详细说明](docs/releases/v1.27.0.md) · [验证记录](docs/verification-v1.27.0.md)

## [1.26.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.26.0) — 2026-11-17

- 适配 CPR 3.51.0（宿主范围 `>=3.51.0,<3.52.0`），SDK 与官方打包工具固定至提交 `ba2afe67d04755a247a9d534115ac168d4db7478`；x86_64 与 ARM64 安装包同步发布。
- 核对插件 SDK、manifest v2、RPC v7、管理能力 v2、维护能力 v1 及插件使用的宿主接口；3.50.0–3.51.0 仅升级调度能力至 v4 并新增额度历史查询接口，插件均未使用，无需调整插件业务代码。
- 同实例升级保留配置、计划、检测历史和指纹库。

[详细说明](docs/releases/v1.26.0.md) · [验证记录](docs/verification-v1.26.0.md)

## [1.25.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.25.0) — 2026-11-15

- 适配 CPR 3.49.0（宿主范围 `>=3.49.0,<3.50.0`），SDK 与官方打包工具固定至提交 `4ee9abf9d2f5889b34202ade7597ff8cd5c2de22`；x86_64 与 ARM64 安装包同步发布。
- 核对插件 SDK、manifest v2、RPC v7、管理能力 v2、维护能力 v1 及插件使用的宿主接口；3.49.0 仅在运行设置中新增额度调度窗口系数，插件未使用该接口，无需调整插件业务代码。
- 同实例升级保留配置、计划、检测历史和指纹库。

[详细说明](docs/releases/v1.25.0.md) · [验证记录](docs/verification-v1.25.0.md)

## [1.24.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.24.0) — 2026-11-14

- 适配 CPR 3.48.0（宿主范围 `>=3.48.0,<3.49.0`），SDK 与官方打包工具固定至提交 `d787195f4ed335a28368c2b334b5ab569b938fbf`；x86_64 与 ARM64 安装包同步发布。
- 核对插件 SDK、manifest v2、RPC v7、管理能力 v2、维护能力 v1 及插件使用的宿主接口；接口与私有状态 schema 不变，无需调整插件业务代码。
- 同实例升级保留配置、计划、检测历史和指纹库。

[详细说明](docs/releases/v1.24.0.md) · [验证记录](docs/verification-v1.24.0.md)

## [1.23.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.23.0) — 2026-11-13

- 适配 CPR 3.47.0（宿主范围 `>=3.47.0,<3.48.0`），SDK 与官方打包工具固定至提交 `0e02a056b5a4fcb9fe204e741cbc20575041d7ba`；x86_64 与 ARM64 安装包同步发布。
- 核对插件包、manifest v2、RPC v7、管理能力 v2、维护能力 v1 及私有状态 schema；现有账户检测、设置、状态和请求日志接口保持兼容。
- 同实例升级保留配置、计划、检测历史和指纹库。

[详细说明](docs/releases/v1.23.0.md) · [验证记录](docs/verification-v1.23.0.md)

## [1.22.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.22.0) — 2026-11-11

- 适配 CPR 3.45.1（宿主范围 `>=3.45.1,<3.46.0`），SDK 与官方打包工具固定至提交 `431992a7a43be32a0fad2fbc8a554732096fa299`；x86_64 与 ARM64 安装包同步发布。
- 账户页与定时检测范围识别宿主新增的 `quota_paused`（额度暂停）账户状态，可按该状态显示和筛选。
- 核对新增的 Client Key 显式预算窗口、Anthropic Messages 入口及账户额度上限能力；插件使用的账户、分组、批量更新、运维错误日志、模型目录与绑定账户模型请求接口保持兼容。
- 保留 RPC v7、管理能力 v2 和既有私有状态 schema，同实例升级保留配置、计划、检测历史及指纹库。

[详细说明](docs/releases/v1.22.0.md) · [验证记录](docs/verification-v1.22.0.md)

## [1.21.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.21.0) — 2026-11-09

- 新增 Linux ARM64（`aarch64-unknown-linux-gnu`）安装包；x86_64 与 ARM64 使用同一插件版本，按安装包名称和 manifest 的 `package.target` 区分架构。
- 后端按编译目标选择私有 Python 的动态加载器与库目录；运行时构建、复用和产物校验按目标核对固定镜像、NumPy wheel 摘要及 ELF 架构。
- 新增 GitHub Actions：PR 与主分支在原生 x86_64、ARM64 runner 上构建并执行完整 RPC 回归；版本标签在两种架构均通过后发布安装包。
- 业务逻辑、评分算法、RPC v7、管理能力 v2 和私有状态 schema 不变，宿主范围仍为 `>=3.44.0,<3.45.0`。感谢 @mfandcc 贡献（#5）。

[详细说明](docs/releases/v1.21.0.md) · [验证记录](docs/verification-v1.27.0.md)

## [1.20.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.20.0) — 2026-11-09

- 适配 CPR 3.44.0（宿主范围 `>=3.44.0,<3.45.0`），SDK 与官方打包工具固定至提交 `c622f085748f812936a7371fcc85d1621fa72ca8`。
- 核对新增代理查询与按代理 ID 请求能力；现有账户检测和指纹库下载接口保持兼容。
- 保留 RPC v7、管理能力 v2 和既有私有状态 schema，同实例升级保留配置、计划、检测历史及指纹库。

[详细说明](docs/releases/v1.20.0.md) · [验证记录](docs/verification-v1.27.0.md)

## [1.19.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.19.0) — 2026-11-08

- 适配 CPR 3.43.0（宿主范围 `>=3.43.0,<3.44.0`），SDK 与官方打包工具固定至提交 `402bc37fbb5c83378cc83cec89e9fa251e4a99c1`。
- 新增「失败后重试」0–99 次配置，默认 4；认证、权限、参数拒绝与宿主预算超时也遵循配置，0 表示只发起首次请求。
- 新增「请求被拒绝后的处理」：失败重试耗尽后，可保留账户调度等待下次自动检测，或停止该账户调度。默认保留，停用前校验账户身份，失败可在报告中单独重试。
- 检测失败不会标记为降智或触发移组；报告保留失败原因、请求记录与配置快照，进度显示任务实际请求次数上限。
- 同实例升级保留配置、计划、历史及指纹库；旧配置自动补齐新字段。

[详细说明](docs/releases/v1.19.0.md) · [验证记录](docs/verification-v1.27.0.md)

## [1.18.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.18.0) — 2026-11-06

### 适配

- 适配 CPR 3.42.0（宿主范围 `>=3.42.0,<3.43.0`），SDK 与官方打包工具固定至 v3.42.0 提交 `7cee4309473949115610288fb7f29b3346e470c2`。
- 核对新版 SDK 的独立排队超时和换号设置；插件未调用运行设置读写接口，检测请求继续固定到所选账户，不参与排队失败换号。
- 继续使用 RPC v7、管理能力 v2、180 秒维护预算和兼容的运维错误日志接口。
- 私有状态 schema 保持兼容，同实例升级保留配置、计划、检测历史及指纹库。

[详细说明](docs/releases/v1.18.0.md) · [验证记录](docs/verification-v1.18.0.md)

## [1.17.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.17.0) — 2026-11-06

### 适配

- 适配 CPR 3.41.2（宿主范围 `>=3.41.2,<3.42.0`），SDK 与官方打包工具固定至 v3.41.2 提交。
- 核对官方 SDK、插件协议及运维错误日志接口，继续使用 RPC v7、管理能力 v2、180 秒维护预算和既有私有状态 schema。
- 同实例升级保留配置、计划、检测历史和指纹库，检测记录继续按账户保留最近 N 条。

[详细说明](docs/releases/v1.17.0.md) · [验证记录](docs/verification-v1.17.0.md)

## [1.16.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.16.0) — 2026-11-04

### 适配

- 适配 CPR 3.40.0（宿主范围 `>=3.40.0,<3.41.0`），SDK 与官方打包工具固定至 v3.40.0 提交。
- 保持 RPC v7、管理能力 v2、180 秒维护预算及私有状态 schema，同实例升级保留配置、计划、检测历史和指纹库。

[详细说明](docs/releases/v1.16.0.md) · [验证记录](docs/verification-v1.16.0.md)

## [1.15.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.15.0) — 2026-11-03

### 变更

- 适配 CPR 3.39.1（宿主范围 `>=3.39.1,<3.40.0`），SDK 与打包工具固定至 v3.39.1。
- 历史记录不再按 3 天清理，改为每个账户保留最近 N 条检测记录。参数配置新增「每账号保留检测记录数」，默认 10，可设 1–100；调小后保存即清理多余旧记录。进行中及等待账户处理的记录不会被清理。
- 旧配置自动补默认值 10；`retentionDays` 字段仅为兼容保留，不再生效。

## [1.14.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.14.0) — 2026-11-02

### 修复

- 修复配置 `503` 等错误码后，CPR 已记录对应上游失败、账户却未被检测的问题。CPR 3.38.1 的用量记录不含 HTTP 状态，`errorCode` 为提供方错误码（如 `server_is_overloaded`）；切换账户后恢复的失败也不会写入用量记录。
- 改为按时间窗口读取 CPR 运维错误日志，匹配上游状态、客户端状态及诊断信息中的 `status=NNN`，包括已切换到其他账户重试的中间失败。
- 排除插件自身发出的检测请求，避免检测失败再次触发检测。
- 新增触发冷却（默认 30 分钟，0–1440）：同一账户在冷却期内最多触发一次，已有活动检测时跳过；已处理日志持久化去重。
- 读取失败不阻塞其他任务，并在页面显示；账户页与参数配置显示触发状态，任务和报告标明触发来源。
- 日志触发的任务可通过「停止日志触发队列」单独停止，不影响手动与定时队列。

### 优化

- 账户页增加统计卡片，整理工具栏，结果、检测来源和账户标签显示更紧凑一致。
- 报告增加摘要与触发来源，突出降级名单模型，配置快照和请求记录可折叠。
- 参数配置按用途分组，新增独立的「请求日志触发」分区；保存栏固定显示并提示未保存修改。
- 检测历史统一样式，支持明暗主题和移动端布局。

宿主范围、SDK、RPC v7、管理能力 v2、UI 0.8.0 与私有状态 schema 不变，同实例升级保留配置、计划、历史和指纹库；旧配置的触发冷却按 30 分钟补齐。

[详细说明](docs/releases/v1.14.0.md) · [验证记录](docs/verification-v1.27.0.md)

## [1.13.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.13.0) — 2026-11-02

### 适配

- 适配 CPR 3.38.1，宿主范围为 `>=3.38.1,<3.39.0`，SDK 与官方打包工具固定到该版本提交。
- 核对新版宿主模型调度、管理接口和私有状态接口，继续使用 RPC v7、管理能力 v2、180 秒维护预算及 UI 0.8.0。
- 保持私有状态 schema，支持现有实例保留配置、计划、历史和指纹库升级。

[详细说明](docs/releases/v1.13.0.md) · [验证记录](docs/verification-v1.13.0.md)

## [1.12.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.12.0) — 2026-11-01

### 适配

- 适配 CPR 3.37.2，宿主范围为 `>=3.37.2,<3.38.0`，SDK 与官方打包工具固定到该版本提交。
- UI 组件库更新至 0.8.0，自定义样式迁移至新版 `z` 主题命名空间，兼容宿主明暗主题与配色桥接。
- 保持 RPC v7、管理能力 v2 与既有私有状态 schema，支持现有实例保留配置和历史升级。

[详细说明](docs/releases/v1.12.0.md) · [验证记录](docs/verification-v1.12.0.md)

## [1.11.1](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.11.1) — 2026-10-31

### 修复

- 使用新的 Release 标签和资产摘要，避免 CPR 缓存旧 GitHub 产物摘要导致安装失败。

## [1.11.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.11.0) — 2026-10-31

### 适配

- 适配 CPR 3.36.0，更新插件宿主范围、SDK 和构建锁定提交。

### 新增

- 可配置请求日志错误码（例如 `503`）；匹配后自动为对应账户排队降智检测，并按请求记录去重。

## [1.10.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.10.0) — 2026-10-29

### 适配

- 使用 CPR 3.35.0 的 SDK 和同版打包工具，继续使用 RPC v7。

### 修复

- 修复历史或账户列表过大时出现「插件管理响应状态、内容类型或正文无效」：按实际 UTF-8 字节数分页，页面自动合并完整列表。
- 分页期间校验数据快照，数据变化时重新读取，避免重复或遗漏；异常超大的单条内容返回可读错误。

[详细说明](docs/releases/v1.10.0.md) · [验证记录](https://github.com/Victor-Tau/cpr-jzjc/blob/v1.10.0/docs/verification.md)

## [1.9.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.9.0) — 2026-10-26

### 适配

- 适配 CPR 3.33.0，插件通信升级为 RPC v7，使用新版 SDK 协作调度。
- UI 组件库更新至 0.7.0，保留 180 秒维护预算与既有私有状态 schema。

[详细说明](docs/releases/v1.9.0.md) · [验证记录](docs/verification-v1.9.0.md)

## [1.8.2](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.8.2) — 2026-10-26

### 改进

- 账户检测列表默认每页显示 100 条，仍可选择 10、20、50、100 条。

[详细说明](docs/releases/v1.8.2.md)

## [1.8.1](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.8.1) — 2026-10-26

### 新增

- 账户检测与检测历史支持「降智 / 未降智 / 其他」结果筛选，可与搜索、订阅、状态和分组组合使用。
- 账户按最新记录归类，历史按每条记录归类；切换筛选重置分页，保留跨页选择和批量操作。

[详细说明](docs/releases/v1.8.1.md)

## [1.8.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.8.0) — 2026-10-26

### 适配与修复

- 适配 CPR 3.32.0 和 RPC v6，显式声明 180 秒维护预算。
- 配合新版宿主移除旧的 30 秒维护截断和 SDK 统一 120 秒截断，为默认 120 秒请求保留收尾空间。
- 请求仍受配置超时、宿主剩余预算和网络期限约束，超时设为 0 也受有限维护预算约束。

[详细说明](docs/releases/v1.8.0.md)

## [1.7.3](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.7.3) — 2026-10-25

### 适配

- 使用 CPR 3.31.1 的 SDK 和同版打包工具重新编译，继续使用 RPC v5、管理能力 v2 和既有状态 schema。

[详细说明](docs/releases/v1.7.3.md)

## [1.7.2](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.7.2) — 2026-10-24

### 修复

- 无效样本不再重启健康的评分进程，减少批量失败导致的反复冷启动。
- 同批回答先保存原始结果，再校验和评分；保存确认超时或重启后可继续处理已保存结果，不重复请求模型。
- 每批请求检查完整可用窗口，预算不足时顺延且不消耗采样尝试；修复 16 路并发下完整窗口超时的判断。
- 正常完成后继续读取宿主流结束通知，避免正常请求被记为取消；凭据撤销时提示刷新凭据或重新授权，并停止检测。

[详细说明](docs/releases/v1.7.2.md)

## [1.7.1](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.7.1) — 2026-10-24

### 变更

- **历史保留策略改为最近 3 天**，移除原有固定 500 条限制；旧配置中的保留天数统一为 3 天，提交和维护时自动清理过期记录，容量仍受宿主存储预算限制。
- 适配 CPR 3.30.2，UI 组件库更新至 0.6.0 并提供简体中文文案。

### 修复

- 修复维护取消后任务长期停在接收阶段的问题，结果不确定的请求会标记为中断。
- 完善并行结果保存、延后评分及账户操作的恢复；已在目标分组时跳过重复移组。
- 进度长时间未更新时显示过期提示。

[详细说明](docs/releases/v1.7.1.md)

## [1.7.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.7.0) — 2026-10-22

### 新增

- 批内并行检测，默认同时检测 4 个账户，并行数可设为 1–16。
- 各账户继续绑定各自路由与代理，评分及状态保存串行执行，手动和自动队列保持交替调度。

[详细说明](docs/releases/v1.7.0.md)

## [1.6.1](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.6.1) — 2026-10-22

### 修复

- 兼容原生 WebSocket 模型事件，修复收到首个元数据事件后提前关闭请求、约一秒内检测失败的问题。
- 无宿主解析视图时解析完整 WebSocket 消息，保留正文、推理、部分结果和上游错误的处理规则。

[详细说明](docs/releases/v1.6.1.md)

## [1.6.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.6.0) — 2026-10-22

### 新增

- 检测历史支持跨页选择、全选筛选结果和批量删除，活动任务及等待账户处理的记录保持保护。
- 定时检测的订阅类型支持多选，留空表示全部，兼容原有单值配置。

[详细说明](docs/releases/v1.6.0.md)

## [1.5.1](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.5.1) — 2026-10-21

### 适配与变更

- 适配 CPR 3.29.7 的 RPC v5、字节形式 HTTP 头及响应元数据，UI 组件库更新至 0.5.0。
- 移除 1.5.0 引入的费用显示、查询、汇总与后台同步，保留检测窗口和评分改进，并兼容历史费用字段。

[详细说明](docs/releases/v1.5.1.md)

## [1.5.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.5.0) — 2026-10-21

### 新增与改进

- 检测结果增加费用显示与请求用量同步，此功能于 1.5.1 移除。
- 预加载评分库，按实际剩余预算立即评分；当时 30 秒维护预算下的请求窗口由约 28 秒延长至约 29 秒。
- 将「未命中降智规则」统一显示为「未降智」，简化进度中的推理字节展示。

[详细说明](docs/releases/v1.5.0.md)

## [1.4.6](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.4.6) — 2026-10-19

### 改进

- 超时、正常流结束或输出达到上限时，允许通过数字样本校验的部分正文继续评分，并在报告中标记。
- 区分正文和推理的接收字节，避免增量与完成快照重复统计。
- 预算充足时在同一维护回调继续评分、账户处理及后续账户检测，减少步骤之间的调度等待。

[详细说明](docs/releases/v1.4.6.md)

## [1.4.5](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.4.5) — 2026-10-18

### 改进

- 手动和自动检测分别排队、去重与保存报告，同一账户的两种任务互不阻塞。
- 新增按来源停止队列，检测时间后显示手动或自动来源，手动任务不改变自动计划的下次执行时间。

[详细说明](docs/releases/v1.4.5.md)

## [1.4.3](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.4.3) — 2026-10-18

### 新增

- 账户页顶部显示自动检测开关、检测周期及下次检测时间。

[详细说明](docs/releases/v1.4.3.md)

## [1.4.2](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.4.2) — 2026-10-18

### 修复

- 有效样本已保存、评分延后时，显示「已获得有效样本，等待评分」，修复长期停留在「正在校验样本」的进度误读。

[详细说明](docs/releases/v1.4.2.md)

## [1.4.1](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.4.1) — 2026-10-18

### 修复

- 修复准备阶段与固定预留时间压缩请求窗口的问题，冷启动准备不足时先保存挑战，在后续回调发出请求。
- 等待重试时显示原因与尝试次数，报告增加请求耗时、流数据量和实际请求窗口。
- 连续两次完整窗口的宿主预算超时会终止任务，避免无效重复请求。

[详细说明](docs/releases/v1.4.1.md)

## [1.4.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.4.0) — 2026-10-18

### 新增与变更

- 确认降智后可移入指定分组，与关闭账户调度独立配置，支持单独重试操作。
- 新增 JSON 配置导出、校验和导入预览，用于重装或迁移；备份不包含凭据、历史或指纹库。
- 新安装默认低置信度阈值为 20%、降智阈值为 90%、连续确认 1 轮、额外复测 1 次、重试间隔 10 秒；当时历史保留为 30 天，此策略于 1.7.1 改为固定 3 天。

[详细说明](docs/releases/v1.4.0.md)

## [1.3.0](https://github.com/Victor-Tau/cpr-jzjc/releases/tag/v1.3.0) — 2026-10-18

### 改进

- 同一次维护回调连续完成准备、请求、校验和评分，减少步骤之间的等待。
- 复用 Python/NumPy 评分进程和指纹库缓存，首次运行时解包移到工作线程。
- 检测期间可独立读取进度、报告和执行取消；活跃任务每秒刷新，空闲每 10 秒刷新，隐藏页面暂停轮询。
- 等待复测的账户不再阻塞其他已就绪账户。

[详细说明](docs/releases/v1.3.0.md)
