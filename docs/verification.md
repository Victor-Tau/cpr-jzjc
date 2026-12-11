# v2.1.12 验证记录

宿主范围为 CPR `>=3.54.0,<3.64.0`。发布平台为 Linux x86_64 和 ARM64，要求 glibc 2.36+。

## 兼容性核对

插件 SDK 与官方打包工具沿用 CPR v3.63.0 的固定提交。升级后仍可读取旧配置和历史中的数字触发码。

## 发布验证

GitHub Actions 负责构建两个 Linux 架构，并运行前端构建、Rust 检查、API 和打包后 RPC 检查。发布任务在两个架构构建成功并校验安装包及 SHA-256 后上传附件。

RPC 用例覆盖无 HTTP 状态码的 WebSocket 失败、同时出现的尝试记录和请求记录、从已保存的上游错误详情读取字符串错误码，以及插件重启后继续显示等待重试的错误码。浏览器通过模拟宿主检查混合触发码的保存与错误码的显示。[功能分支构建](https://github.com/Victor-Tau/cpr-jzjc/actions/runs/48743750093) · [发布工作流](https://github.com/Victor-Tau/cpr-jzjc/actions/workflows/build.yml)

## 历史验证

[2.1.11](https://github.com/Victor-Tau/cpr-jzjc/blob/v2.1.11/docs/verification.md)、[2.1.10](https://github.com/Victor-Tau/cpr-jzjc/blob/v2.1.10/docs/verification.md)、[2.1.9](https://github.com/Victor-Tau/cpr-jzjc/blob/v2.1.9/docs/verification.md)、[2.1.8](https://github.com/Victor-Tau/cpr-jzjc/blob/v2.1.8/docs/verification.md)、[2.1.7](https://github.com/Victor-Tau/cpr-jzjc/blob/v2.1.7/docs/verification.md)、[2.1.6](verification-v2.1.6.md)、[2.1.5](verification-v2.1.5.md)、[2.1.4](verification-v2.1.4.md)、[2.1.2](verification-v2.1.2.md)。
