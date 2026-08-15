# Design

## Source of truth

- Status: Active
- Last refreshed: 2026-08-14
- Primary product surfaces: DeepSeek Flash/Pro 一键接入与安全切换、换 Key、连接状态、设置、配置恢复与冲突处理
- Evidence reviewed: `产品文档/README.md`、`开发文档/README.md`、`apps/desktop/src/`、`tests/e2e/`、`产品文档/assets/高保真/`、DeepSeek 官方 Codex 接入文档

## Brand

- Personality: 像可信的安全工具一样直接、克制、可靠。
- Trust signals: DeepSeek 官方接入方式、修改前保护、Key 安全存储、写后复核、明确证据、可恢复。
- Avoid: 多模型市场感、开发者控制台感、技术术语堆叠、未验证的“已可用”。

## Product goals

- Goals: 把 DeepSeek 官方 Codex 命令行接入能力产品化为安全、可验证、可恢复的 macOS/Windows 桌面控制面。
- Goals: 用户选择 Flash/Pro、输入 Key 并点击一次；其余检测、保护、验证、写入和打开 Codex 自动完成。
- Goals: 已接入用户能看见当前实际模型，并在 Flash/Pro 间安全切换；失败时保留原模型和 Key。
- Goals: 返回用户一眼看懂当前状态，并能打开 Codex、换 Key、验证状态或恢复接入前配置。
- Non-goals: DeepSeek 之外的供应商或模型、Base URL、协议选择、插件保活、插件或 Skill 市场、通用诊断中心。
- Success signals: 一页一主动作；成功声明有证据；换 Key 失败保留当前凭据；恢复不静默覆盖外部修改。

## Personas and jobs

- Primary personas: 希望在 Codex 中使用 DeepSeek、但不想操作终端或手工维护配置的普通用户。
- User jobs: 一键启动；知道是否安全接入；换 Key；出错时知道有没有改坏；随时恢复。
- Key contexts of use: 首次使用、已有 Codex 配置、Codex 正在运行、外部工具改过配置、网络或 Key 失败。

## Information architecture

- Primary navigation: DeepSeek、连接状态、设置。
- Core routes/screens: Codex 前置检测、接入、进度、接入成功、已接入、失败、恢复冲突、恢复成功、设置、连接状态。无冲突恢复从“恢复接入前配置”一次点击完成；只有外部修改才进入冲突页。
- Content hierarchy: 当前状态与唯一主动作 > 简短保护承诺 > 详细证据 > 脱敏技术信息。

## Design principles

- 像杀毒软件一样傻瓜式：状态一眼看懂，首页一个主按钮，其余工作自动完成。
- 快速但不跳过保护：通常不到一分钟，不承诺秒级；验证后才写入或替换。
- 证据先于乐观文案：区分配置复核、打开 Codex 和真实模型请求验证。
- 异常只给一个下一步：说明配置是否变化，并提供唯一主要修复动作。
- Tradeoffs: 不自动强制关闭正在运行的 Codex，避免丢失工作；明确提示完全退出后重开。

## Visual language

- Color: DeepSeek 蓝用于主要动作；绿色只表示已验证；琥珀/红色只表示需处理；背景保持中性。
- Typography: 中文系统无衬线字体；标题短而明确；技术证据降级显示。
- Spacing/layout rhythm: 8px 基础节奏；主流程宽松；恢复外部变化时只显示一次非技术化安全确认，不展示字段或差异表。
- Shape/radius/elevation: 低圆角、轻边框、少量阴影，接近桌面安全工具而非营销网站。
- Motion: 只使用短时状态过渡和进度反馈；支持 reduced motion。
- Imagery/iconography: 线性图标，状态图标必须同时配文字，不能只依赖颜色。

## Components

- Existing components to reuse: `Sidebar`、`WindowChrome`、各状态 Screen、恢复组件、`EvidencePanel`。
- New/changed components: Flash/Pro 模型选择器、目标模型进度、实际模型证据、连接状态自动刷新与新鲜度、换 Key 模式、恢复凭据和重启说明。
- Variants and states: first-connect、switch-model、replace-key、checking、fresh、refresh-error、needs-attention、restore-protected-confirm、restore-progress、restore-success。
- Token/component ownership: 继续扩展 `apps/desktop/src/styles.css`，不增加 UI 框架。

## Accessibility

- Target standard: WCAG 2.2 AA 的适用桌面 WebView 要求。
- Keyboard/focus behavior: 页面切换聚焦主标题；弹窗锁定并归还焦点；macOS `⌘W` 正常关闭。
- Contrast/readability: 满足 AA；状态不能只靠颜色。
- Screen-reader semantics: 进度、刷新和错误使用 `aria-live`；模型选择使用有名称的单选组；恢复确认只有一个明确主动作。
- Reduced motion and sensory considerations: 尊重 reduced motion；200% 缩放不遮挡主动作。

## Responsive behavior

- Supported breakpoints/devices: 默认 1280×820，最低 1080×720；覆盖现有高保真视口。
- Layout adaptations: 大屏固定侧栏；窄窗口压缩间距；弹窗窄屏纵向排列按钮。
- Touch/hover differences: 所有动作有明确 focus 状态，不依赖 hover 才可理解。

## Interaction states

- Loading: 初次读取显示只读安全检查，明确不会修改配置或保存 Key；读取失败或超时只提供一次真实重试。进入连接状态页自动重新验证，避免陈旧绿色状态。
- Empty: Key 为空时主按钮禁用；保存后永不回显。
- Prerequisite: 未检测到可用 Codex 时不显示 Key 输入，不允许开始接入；只提供重新检测和官方安装说明。
- Error: 显示原因、配置影响、唯一修复动作和脱敏诊断 ID。
- Success: 只显示实际证据；真实请求未验证时说明如何在 Codex 中确认。
- Disabled: 空 Key或操作中时禁用主动作；恢复事务启动后立即锁定重复操作。
- Offline/slow network: 保持原配置；区分网络、限流、额度和服务异常。

## Content voice

- Tone: 短、具体、可执行，像桌面安全工具，不像开发文档。
- Terminology: “接入前配置”而非“官方配置”；“重新验证接入状态”区别于“重新检测 Codex 环境”。
- Microcopy rules: 主按钮写清唯一下一步；“打开 Codex 发送测试消息”用于把真实请求确认合并为一个傻瓜式下一步。不写“可直接使用”除非真实请求已验证；切换/换 Key 必须说明失败保留当前状态；恢复必须说明 Key 删除与重启边界。

## Implementation constraints

- Framework/styling system: React、TypeScript、Vite、Tauri 2、现有 CSS。
- Design-token constraints: 复用现有变量，不增加依赖。
- Performance constraints: 状态刷新复用 `get_deepseek_state`，不新增公共命令或后台轮询。
- Compatibility constraints: macOS、Windows；公共 Tauri 命令保持五个。
- Test/screenshot expectations: 单元、E2E、键盘/焦点、200% 缩放、reduced motion；文案调整后重新审批视觉基准。

## Open questions

- [ ] 后续是否增加经用户确认后重启 Codex；当前只打开 Codex并提示已有窗口完全退出后重开。
- [ ] 后续能否在不读取用户对话的前提下自动验证真实 DeepSeek 请求；当前由用户在 Codex 中确认。
