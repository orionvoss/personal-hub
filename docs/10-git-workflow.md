# Git 与 GitHub 协作

本项目使用 WSL `Project` 中的 Git，在 `/root/Project` 维护工作区和版本历史；GitHub 公开仓库是远端。Windows 通过 `wsl.exe` 调用，不另建一份 Windows 工作副本。

## 仓库和本地配置

- GitHub： [orionvoss/personal-hub](https://github.com/orionvoss/personal-hub)，公开仓库。
- `origin`：`git@github.com:orionvoss/personal-hub.git`，复用既有 SSH 身份、主机校验和代理路由。
- 主分支：`main`；每项开发使用短期 `feat/...`、`fix/...` 或 `refactor/...` 分支，文档维护可用 `docs/...`。
- 提交身份使用用户确认的 GitHub 账户姓名和邮箱，仅设置本仓库的 `user.name`、`user.email`，不修改全局 Git 配置。
- 本仓库设置 `pull.ff=only`、`push.default=simple`、`fetch.prune=true`；不自动强制推送或重写共享历史。
- `.gitattributes` 将跟踪的通常文本统一为 LF；原始环境证据不纳入 Git，原文件不改动。

源码交付包含当前已验收的源码、迁移、Cargo.lock、产品/架构/运行/验收文档和必要脚本。原始环境证据、阶段 0 环境报告和环境专用交接文档只留本地并忽略；不上传原始交接 ZIP、数据库、凭据、备份、构建目录和本地临时文件。数据库备份不进入 Git，备份与恢复按[运行指南](operations.md#本机备份校验和恢复)执行。

## 日常工作

每次开始先检查工作区；已有未提交改动时，先判断归属并保存到当前任务分支，不自动丢弃或 stash。工作区干净后在 WSL 执行：

```bash
cd /root/Project
git status --short --branch
git fetch --prune origin
git switch main
git pull --ff-only
git switch -c feat/task-name
```

`feat/task-name` 是示例，按实际任务取名。若快进同步失败，检查分歧后解决，不使用 reset --hard、清理文件或 force push 来绕过。

完成实现后运行与改动相称的验收，并检查差异。开发阶段优先编译和受影响的定向场景；完整产品交付前运行一次 `check-server.sh`，通过后不因文案等无关变化重复全套。首次纳入的新文件还需明确检查其内容及忽略规则：

```bash
./scripts/check-server.sh
git diff
git status --short
git add -p
git diff --cached
git diff --cached --check
git commit -m "feat: describe the completed change"
git push -u origin HEAD
```

`git add -p` 只处理已跟踪文件；新增源码、迁移等文件需按实际文件名使用 `git add -- 文件路径` 加入，加入前先检查。提交消息说明完成的行为，可按 `feat:`、`fix:`、`docs:`、`chore:` 区分，不将敏感内容写入提交信息。

个人单人开发默认在本地验收后将任务分支快进合并到 main；需要专门审查或多人协作时再创建 PR：

```bash
git switch main
git pull --ff-only
git merge --ff-only feat/task-name
git push origin main
git status --short --branch
git rev-parse HEAD
git ls-remote origin refs/heads/main
```

最后两个 SHA 应一致。若 main 在任务期间前进导致不能快进，先检查提交和冲突，完成整合与必要复验后再合并。不覆盖其他人的远端提交，不擅自 rebase 已推送分支后强推。

### 合并后及时清理任务分支

每次合并并确认 GitHub 上的 `main` 已同步后，在本次任务收尾时删除已合并且不再使用的本地和远端任务分支，避免累积。确认待删分支的本地和远端最新提交均已包含在 `origin/main` 中，且没有未关闭的 PR 或其他工作仍在使用该分支。

```bash
git push origin --delete feat/task-name
git branch -d feat/task-name
```

只删除实际存在的分支。若发现独有提交、分支仍在使用或归属不明，保留并说明原因。不要批量按名称删除或用 `-D` 强制删除。保留 `main`、长期维护分支、标签和 Release。

## Windows 调用

在任意 PowerShell 工作目录，可显式指向同一个 WSL 项目：

```powershell
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh git status --short --branch
wsl.exe -d Project --cd /root/Project -- /root/Project/scripts/dev-env.sh git fetch --prune origin
wsl.exe -d Project -- /root/Project/scripts/check-server.sh
```

dev-env.sh 只影响当前子进程，不改写全局环境。无须改动现有 SSH、代理或系统配置；认证或远端异常时保留现场，说明具体错误。

## 源码交付检查

- 保留 Cargo.lock，提交时一起纳入有意的必要依赖变化；不借上传升级依赖。
- 不跟踪默认 data、数据库及其侧文件、密钥、令牌、本地配置、备份、target、工具缓存或原始交接 ZIP。
- 选在项目内的自定义数据库，必须位于已忽略的 data 目录或具备数据库后缀；其他文件名应先补充精确忽略规则。
- 原始环境证据、环境专用交接文档和阶段 0 环境报告保留在本地，不跟踪、不上传；新日志同样先留本地。
- 备份目录、恢复目录、manifest.json、摘要、会话请求头和 .personal-hub-pending-* 均为本地制品。即使文件是 JSON/文本也不能上传；测试夹具在运行时生成，不提交数据库或真实备份。
- 每次上传核对 staged 文件和差异；不能仅凭 .gitignore 推断已跟踪文件一定安全。
- 不将远端访问令牌、SSH 私钥或含凭据的 URL 放入 origin、脚本和文档。
