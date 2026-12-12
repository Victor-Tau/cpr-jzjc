# v2.1.13 验证记录

宿主范围为 CPR `>=3.54.0,<3.65.0`。发布平台为 Linux x86_64 和 ARM64，要求 glibc 2.36+。

## 兼容性核对

插件 SDK 与官方打包工具固定到 [CPR v3.64.0](https://github.com/zyycn/codex-proxy-rs/commit/a3d14082b777eac3e34b27509dcf5839b2532361)。插件协议仍为 7，私有状态声明保持不变。

## 发布验证

GitHub Actions 负责构建两个 Linux 架构，并运行前端构建、Rust 检查、API 和打包后 RPC 检查。发布任务在两个架构构建成功并校验安装包及 SHA-256 后上传附件。

RPC 回归覆盖过载错误码触发、大型指纹库写入和回退、超出预算时保留已有版本。[发布工作流](https://github.com/Victor-Tau/cpr-jzjc/actions/workflows/build.yml)

## 历史验证

[2.1.12](https://github.com/Victor-Tau/cpr-jzjc/blob/v2.1.12/docs/verification.md)、[2.1.11](https://github.com/Victor-Tau/cpr-jzjc/blob/v2.1.11/docs/verification.md)、[2.1.10](https://github.com/Victor-Tau/cpr-jzjc/blob/v2.1.10/docs/verification.md)、[2.1.9](https://github.com/Victor-Tau/cpr-jzjc/blob/v2.1.9/docs/verification.md)、[2.1.8](https://github.com/Victor-Tau/cpr-jzjc/blob/v2.1.8/docs/verification.md)、[2.1.7](https://github.com/Victor-Tau/cpr-jzjc/blob/v2.1.7/docs/verification.md)、[2.1.6](verification-v2.1.6.md)、[2.1.5](verification-v2.1.5.md)、[2.1.4](verification-v2.1.4.md)、[2.1.2](verification-v2.1.2.md)。
