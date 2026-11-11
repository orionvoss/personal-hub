# 网页第三方来源与许可

本目录记录 2026-11-11 UI 重设计采用的第三方样式及布局参考。采用的分发版本已经固定；Tabler 版本仅记录本次选型核对。网页不在运行时请求上游站点。

| 项目 | 本仓库使用方式 | 许可与来源 |
|---|---|---|
| Basecoat 1.1.0（`basecoat-css`） | 内置未经修改的预编译默认 Vega 样式，保存为 `web/shared/basecoat-1.1.0.min.css` | MIT；完整声明见 [basecoat-1.1.0.txt](basecoat-1.1.0.txt)。来源为 [1.1.0 分发 CSS](https://cdn.jsdelivr.net/npm/basecoat-css@1.1.0/dist/basecoat.cdn.min.css)、[同版本许可](https://cdn.jsdelivr.net/npm/basecoat-css@1.1.0/LICENSE.md)及[安装文档](https://basecoatui.com/installation/) |
| Tailwind CSS 4.3.1 | Basecoat 分发 CSS 内包含的已编译样式；保留文件开头的版本与 MIT 声明 | MIT；完整声明见 [tailwindcss-4.3.1.txt](tailwindcss-4.3.1.txt)，上游为 [v4.3.1 LICENSE](https://github.com/tailwindlabs/tailwindcss/blob/v4.3.1/LICENSE) |
| Tabler 1.7.4（`@tabler/core`） | 仅参考工作区信息布局，未引入或分发 Tabler 的 CSS、JavaScript、字体、图片或页面模板 | [1.7.4 包元数据](https://cdn.jsdelivr.net/npm/@tabler/core@1.7.4/package.json)声明 MIT；[项目许可](https://github.com/tabler/tabler/blob/dev/LICENSE) |

Basecoat 文件与上述版本分发文件逐字节一致：**236,766 字节**，SHA-256 为 `e6354ef1e99adc94257e579507f18cb00307a08cc2b976deb320368eb7c28e70`。本项目的颜色、间距、原生控件和 CSP 兼容调整放在独立的 `web/shared/workspace.css` 与领域 CSS 中，不改写第三方分发文件。更新时同时核对版本、分发内容、许可声明和本记录。

Tabler 的具体布局参考为[统一侧栏](https://preview.tabler.io/layout-fluid-vertical.html)、[邮件工作区](https://preview.tabler.io/email-inbox.html)和[任务列表](https://preview.tabler.io/tasks-list.html)。这些页面是设计参考，产品只加载一套 Basecoat 组件体系。

Basecoat CSS 通过 Rust `include_str!` 内置，登记在 `src/core/http/shared_assets.rs`，由当前 Personal Hub 服务以 `/assets/shared/basecoat-1.1.0.min.css` 同源提供，并参与统一静态资源清单和离线缓存内容哈希。页面依次加载 Basecoat、共享工作区和领域样式。交互由已有原生 JavaScript 与浏览器 `dialog`、`details` 等实现；未引入 Basecoat JavaScript 包、Tailwind 编译器、运行时 CDN、远程字体、Python／Node 构建依赖或常驻服务。

分发含上述样式的源码或发布包时，应随附本目录中的相应版权与许可声明。`scripts/package-release.sh` 与 `scripts/install.sh` 通过 `deploy/common.sh` 的固定白名单复制本说明及两份完整许可，因此源码、发布包和安装目录均保留这些声明。
