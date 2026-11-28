# v2.1.7 验证记录

宿主范围为 CPR `>=3.54.0,<3.60.0`。发布平台为 Linux x86_64 和 ARM64，要求 glibc 2.36+。

## 兼容性核对

对照 CPR v3.57.2 与 v3.59.0 官方源码，SDK 变更涉及本插件未使用的运行设置接口，官方打包工具源码未变。SDK 与打包工具固定到 CPR v3.59.0 提交 `4fc8f836be0b2a580350634a7a99c69909ea4d88`。本版不改变检测逻辑或数据格式。

## 发布验证

本次按快速发布要求，不重复执行本地完整测试；通过 GitHub Actions 构建两个 Linux 架构，保留既有前端构建、Rust 检查、API 和打包后 RPC 检查。发布任务在两个架构构建成功并校验安装包及 SHA-256 后上传附件。

[发布工作流](https://github.com/Victor-Tau/cpr-jzjc/actions/workflows/build.yml)。本次未进行真实 CPR 3.59.0 宿主安装联调。

## 历史验证

[2.1.6](verification-v2.1.6.md)、[2.1.5](verification-v2.1.5.md)、[2.1.4](verification-v2.1.4.md)、[2.1.2](verification-v2.1.2.md)。
