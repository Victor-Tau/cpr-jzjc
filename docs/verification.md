# v2.1.8 验证记录

宿主范围为 CPR `>=3.54.0,<3.62.0`。发布平台为 Linux x86_64 和 ARM64，要求 glibc 2.36+。

## 兼容性核对

对照 CPR v3.59.0 与 v3.61.0 官方源码，宿主调整了 RPC 取消确认的等待机制。SDK 的 Rust 源码和官方打包工具源码在两个版本中一致，均固定到 CPR v3.61.0 提交 `cad1a9245e0442e01be334aaa808964dee105133`。

## 发布验证

本地核对版本、SDK 锁定和发行说明的一致性。GitHub Actions 负责构建两个 Linux 架构，并运行前端构建、Rust 检查、API 和打包后 RPC 检查。发布任务在两个架构构建成功并校验安装包及 SHA-256 后上传附件。

本次未进行 CPR 3.61.0 宿主安装联调。[发布工作流](https://github.com/Victor-Tau/cpr-jzjc/actions/workflows/build.yml)。

## 历史验证

[2.1.7](https://github.com/Victor-Tau/cpr-jzjc/blob/v2.1.7/docs/verification.md)、[2.1.6](verification-v2.1.6.md)、[2.1.5](verification-v2.1.5.md)、[2.1.4](verification-v2.1.4.md)、[2.1.2](verification-v2.1.2.md)。
