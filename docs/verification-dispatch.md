# 2.1.17-rc.2 调度验证

## 宿主依据

2026-12-15 核对了 Codex Proxy RS 主分支 [9a4520d](https://github.com/zyycn/codex-proxy-rs/commit/9a4520d531e54e06823d3db8ac4dc51df7693180)。该提交的[版本文件](https://github.com/zyycn/codex-proxy-rs/blob/9a4520d531e54e06823d3db8ac4dc51df7693180/release/version.yaml)标记为 3.66.0-rc.3。本次保留插件原有的 SDK 固定提交和宿主兼容范围。

- [维护循环](https://github.com/zyycn/codex-proxy-rs/blob/9a4520d531e54e06823d3db8ac4dc51df7693180/backend/crates/gateway-plugin/runtime/src/generation/maintenance.rs#L193-L235)在上一次回调结束后通常等待 30 秒。配置发布可以提前触发维护，回调出错时延迟 5 秒重试。提交插件私有任务没有对应的宿主唤醒接口。
- [管理请求](https://github.com/zyycn/codex-proxy-rs/blob/9a4520d531e54e06823d3db8ac4dc51df7693180/backend/crates/gateway-plugin/runtime/src/adapter/management/mod.rs#L98-L116)使用独立的管理阶段预算。[管理页面请求时限](https://github.com/zyycn/codex-proxy-rs/blob/9a4520d531e54e06823d3db8ac4dc51df7693180/frontend/src/api/modules/plugins/extensions.ts#L5)为 180 秒，插件为管理调用声明 170 秒，给返回响应留出余量。
- [模型调用合同](https://github.com/zyycn/codex-proxy-rs/blob/9a4520d531e54e06823d3db8ac4dc51df7693180/backend/crates/gateway-plugin/sdk/docs/capabilities.md#L243-L265)允许显式指定计量 Key。模型流归属于创建它的调用，调用结束后不能继续使用该流。

## 工作方式

1. 页面先通过 `POST api/submit` 保存任务，再异步发起 `POST api/dispatch`。执行请求只推进已有任务。只有维护入口会扫描错误日志、创建到期计划和检查指纹库更新。
2. 页面轮询 `GET api/progress` 时读取 `dispatchReady`。即使进度版本没有变化，重试到期后也能触发执行。读取进度本身不会发起模型请求。
3. 页面和维护共用队列，每轮先让就绪任务各有一次机会。并发位置释放时可以继续发送后续账户的请求。短间隔重试在当前调用预算充足时继续，等待期间释放管理锁，提交和取消会唤醒等待。
4. 已发出且尚未保存回答的请求被宿主取消后会标记为中断，以免自动重复计费。其他排队任务可由下一次维护接手。

## 本地实测

使用 Linux x86_64 安装包里的插件进程、RPC v7 模拟宿主和模拟模型回答。下表记录调度行为，真实网络、账户限流和模型耗时另计。

| 场景 | 结果 |
| --- | --- |
| 同一账户连续三个挑战 | 2.1.16 需要三次维护回调。候选版在一次页面执行请求中完成，无需维护回调 |
| 首次返回 503，默认重试间隔 10 秒 | 从提交起约 0.014 秒发出首次请求，约 10.022 秒发出重试请求，随后完成 |
| 两个账户各三次采样、一次零间隔复测，并行数为 1 | 一次维护回调交替发出 12 次请求，日志只读取一次 |
| 并行数为 2，首个请求延迟 | 第三个账户在慢请求返回前使用已空出的位置 |
| 管理请求与维护重叠 | 维护等待账户列表读取结束，随后执行一次检测 |
| 执行中宿主取消管理请求 | 未知结果标为中断，其余排队任务由维护接手，未重复发送 |
| 从 2.1.16 或 2.1.17-rc.1 升级 | 保留设置、定时计划、历史和指纹库，未重放旧请求 |

在仓库根目录可用以下命令复查调度回归。完整测试环境见[开发与构建](development.md)。

```bash
cargo build --manifest-path backend/Cargo.toml --locked
python3 scripts/protocol_smoke.py -v -k dispatch -k continues_challenges -k waits_for_accounts_lock -k retry_sleep
```
