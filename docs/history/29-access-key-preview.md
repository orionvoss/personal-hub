# 访问密钥与本机试用验收

> 历史交付记录，以下命令、版本与验收成绩保留当时事实。当前使用见[运行指南](../operations.md)，文档分类见[阶段索引](../06-phase-one.md)。

## 试用入口

Windows 通过回环打开日程和记账。WSL 服务于 2026-11-09 23:44（香港时间）启动，运行版本为 Personal Hub 0.1.0、schema 14。新试用库为 `/root/Project/data/key-preview/personal-hub.sqlite3`，目录和数据库权限分别为 0700、0600。服务已从 Windows 通过健康检查，等所有者在实例主机执行 `owner init` 后首次登录。验收写入均使用独立临时库。 [日程](http://127.0.0.1:3001/calendar) · [记账](http://127.0.0.1:3001/finance) · [运行指南](../operations.md)

既有 `data/local-preview/` 和 `credentials/local-preview.header` 为保护对象。将来如需切换旧实例，须授权选定数据库的备份、校验与转换。转换会撤销旧账号会话，保留业务数据、世代、同步状态和原收据。 [旧库转换步骤](../operations.md#本机密钥管理与旧库转换)

## 验收记录

| 香港时间 | 命令或客户端 | 结果 |
|---|---|---|
| 2026-11-09 23:04 | `wsl.exe -d Project -- /root/Project/scripts/check-server.sh`，交接 SHA `6f77b8115609ab697a32f2e718249f647ce77cdb` | 67 个单元测试、135 个进程／HTTP 场景通过，其中 19 个 MCP 场景 |
| 2026-11-09 23:19–23:29 | 经 `scripts/dev-env.sh` 运行 `cargo test --locked --test device_sync core::owner_access` 和 `cargo test --locked --test device_sync mcp::` | 3 个认证场景、19 个真实 stdio 场景通过。原始 schema 13 结构的备份可严格校验并恢复，伪造旧用户名会被拒绝。原库转换保留游标、候选与成功／冲突收据 |
| 2026-11-09 23:22–23:27 | Windows Chromium，独立端口 33469 | 单一密钥输入、错误密钥、粘贴／Enter、刷新、跨页、退出、到期及撤销通过。丢弃已提交的 HTTP 200 后，轮换拒绝旧密钥，重登以原客户端、恢复证明、世代、键及正文重放 |
| 2026-11-09 23:29–23:33 | Windows Chromium，独立端口 33471，1280 和 390 像素视口 | 日程待办新增与编辑、计划／截止／完成、单次定时事件、全天重复及单次例外恢复、日期切换与筛选空状态通过。记账收入／支出／转账、筛选、汇总及周期确认通过 |
| 2026-11-09 23:37 | `cargo build --release --locked --target x86_64-pc-windows-gnu` 后由 Windows 直接运行原生 `personal-hub.exe`，官方 rmcp 3.8.0 客户端经 stdio 启动 | 发现 53 个工具和只读 22 个工具，实际调用结果按 tools/list 返回的 outputSchema 校验。首次接入、基线、写入、轮换后旧会话无法读取缓存、原身份重登及原收据重放通过 |
| 2026-11-09 23:42 | `wsl.exe -d Project -- /root/Project/scripts/check-server.sh`，交付代码 | 格式、严格 Clippy、67 个单元测试、136 个进程／HTTP 场景及服务构建通过，其中 19 个 MCP 场景 |

旧版在 390 像素下把 `0.00000001` 显示为 `0.00`，记账编辑器缺少可访问名称，未来日期只有浏览器原生提示。修复后八位金额贯穿账户余额、交易、每日和月汇总。未来日期显示带 `Asia/Hong_Kong` 参考日期的表单反馈。长账期表单可纵向滚动且确认区留在对话框可视范围内，Escape 关闭后焦点返回原按钮。周期账单待处理时主账户余额为 `109.46913567`，手动确认 `1.00000002` 后为 `108.46913565`，可通过账期与交易筛选交叉核对。

认证演练和业务界面使用不同临时库。隔离 TLS 回归覆盖匹配 Host／Origin、Secure Cookie、MCP 证书链与主机名。手机宽度通过 Windows 浏览器视口模拟。本机试用使用回环地址，正式域名、公网部署与真实旧库切换另定。
