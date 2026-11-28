# v2.1.10 验证记录

清单声明宿主范围为 CPR `>=3.54.0`。本次按 CPR v3.59.0 提交 `4fc8f836be0b2a580350634a7a99c69909ea4d88` 验证。SDK 和官方打包工具固定于该提交，本插件不调用 v3.59.0 修改的 `settings.Load`、`settings.Replace`，使用的清单 v2、进程 RPC v7 和管理能力 v2 保持一致。

- macOS ARM64 在 Apple 芯片 Mac 原生构建。`scripts/package.sh` 完成格式检查、Clippy、28 项 Rust 单元测试、前端构建、API 分页以及包内进程评分检查。运行 `python3 scripts/protocol_smoke.py --binary <包内二进制> -v` 验证 RPC。
- Linux x86_64 和 ARM64 由 [构建工作流](https://github.com/Victor-Tau/cpr-jzjc/actions/workflows/build.yml) 执行原生打包与包内 RPC 回归，发布包要求 glibc 2.36 或更新版本。
- 在隔离的 macOS ARM64 CPR v3.59.0 宿主中通过上传预检、安装与自动启用，读取页面资源和账户列表，核对内置指纹库并保存、读回插件配置。模型响应与账户处置由本地 RPC 回归夹具验证。
