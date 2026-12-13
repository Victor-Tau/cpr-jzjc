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
