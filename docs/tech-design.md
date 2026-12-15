# Slate 2.0 (Tauri) 技术设计文档

## 1. 背景 (Context)

Slate 目前是一个纯原生 macOS SwiftUI 应用，用于在 `~/.agents/skills-suites` 中集中管理本地 AI Agent Skills（`SKILL.md` 格式），将技能编组为命名方案（Slates），并一次性导出到目标项目的 `.claude/skills` 与 `.agents/skills`。

本次改造将在 `feat/tauri` 分支上将 Slate 重构为 **Tauri 2（Rust + React/TypeScript）跨平台桌面应用**，实现 macOS 与 Windows 双端支持，并将项目导出能力升级为**完全兼容 `npx skills`（`vercel-labs/skills`）生态的项目级增/改/删托管同步**，同时在 Store 中支持 `SKILL.md` 及附属文件的直接编辑保存。

---

## 2. 目标与非目标 (Goals & Non-Goals)

### Goals
- **双端兼容**：一套代码产出 macOS 与 Windows 桌面端安装包，处理平台差异（路径分隔符、macOS GUI `PATH` 探测、Windows 子进程无黑框执行）。
- **零迁移兼容旧数据**：沿用 `~/.agents/skills-suites/` 目录结构、`slates.json` 格式及 Git SSH 备份仓库，现有 macOS Slate 用户数据直接可用。
- **委托 `skills` CLI 处理项目写入**：所有项目级写入、多 Agent 软链/Windows Junction 及卸载均委托给用户本机的 `skills` CLI；未安装时在 UI 内提供检测与一键安装引导。
- **项目级托管同步（增 / 改 / 删）**：记录每个 Slate 同步过的本机项目与上次同步快照，支持 Diff 预览、内容修改自动替换、从 Slate 移除的技能同步卸载，且默认不破坏项目内外部手动安装的技能。
- **Store 内直接编辑保存**：在技能详情页支持渲染预览与源码编辑保存，保存后自动触发关联项目的“待同步”状态提示。

### Non-Goals
- **不再提供 Link 导出模式**：不再支持从 `~/.agents/skills-suites` 直接 `ln -s` 到项目目录，统一采用项目内 Copy + Agent 自动软链（由 `skills` CLI 完成）。
- **不维护 `skills-lock.json`**：不解析、不校验、不主动生成或改写项目的 `skills-lock.json`。
- **不内置锁定版本的 `skills` 包**：不把 Node.js 或固定版本的 `skills` 打包进安装包，直接使用用户本机环境中的 `skills` CLI。
- **首期不做云端市场浏览与 LLM 沙盒测试**：导入仍聚焦本地目录、Git 仓库以及粘贴 `npx skills add ...` 指令解析。

---

## 3. 现状 (Current State)

当前 `main` 分支为纯 SwiftUI/Xcode 工程：
- **路径与配置**：[Paths.swift](file:///Users/SG4378/Documents/dev/tools/slate/Slate/Core/Paths.swift) 定义 `~/.agents/skills-suites` 与 `slates.json`；[SlateConfig.swift](file:///Users/SG4378/Documents/dev/tools/slate/Slate/Core/SlateConfig.swift) 读写 `{"slates":[{"name": "...", "skills": ["..."]}]}`。
- **扫描与分组**：[StoreScanner.swift](file:///Users/SG4378/Documents/dev/tools/slate/Slate/Core/StoreScanner.swift) 递归扫描含 `SKILL.md` 的目录并解析 YAML Frontmatter（`name` / `description`）；[StoreGroups.swift](file:///Users/SG4378/Documents/dev/tools/slate/Slate/Core/StoreGroups.swift) 按一级目录分组。
- **导入**：[Importer.swift](file:///Users/SG4378/Documents/dev/tools/slate/Slate/Core/Importer.swift) 支持本地目录和 [Git.swift](file:///Users/SG4378/Documents/dev/tools/slate/Slate/Core/Git.swift) 克隆的仓库（`owner/repo` 或 URL），拷贝时跳过 `.git`。
- **导出（将被替代）**：[Exporter.swift](file:///Users/SG4378/Documents/dev/tools/slate/Slate/Core/Exporter.swift) 硬编码写入 `.agents/skills` 与 `.claude/skills`，支持 `.link` 和 `.copy` 两种一次性写入模式，无项目关联记忆，也无法同步删除。
- **备份**：[Backup.swift](file:///Users/SG4378/Documents/dev/tools/slate/Slate/Core/Backup.swift) 对 `~/.agents/skills-suites` 执行 `git status` 变更汇总、`git commit` 与 `git push`。

---

## 4. 总体架构设计 (Proposed Design)

采用 **Rust Workspace + Tauri 2 + React/TypeScript** 三层架构：核心业务逻辑完全下沉至纯 Rust crate `slate-core`，不耦合 Tauri 运行时，便于单测和未来按需复用为 CLI；`src-tauri` 仅作为薄 IPC 与窗口宿主层。

```plantuml
@startuml
skinparam componentStyle rectangle

package "Frontend (React 19 + TypeScript + Tailwind)" {
  [Store & Editor UI] as UI_Store
  [Slates & Sync UI] as UI_Slates
  [CLI Setup Banner / Settings] as UI_Env
  [Backup Review Sheet] as UI_Backup
}

package "Tauri Host (src-tauri)" {
  [IPC Commands & Events] as IPC
  [Native Dialog / Window / Updater] as Host
}

package "Core Library (crates/slate-core)" {
  [store & editor] as Core_Store
  [importer] as Core_Import
  [slates] as Core_Slates
  [sync_engine] as Core_Sync
  [cli_env] as Core_Env
  [backup] as Core_Backup
  interface "CliRunner / GitRunner" as Trait_Runner
}

package "Local System & External Tools" {
  database "~/.agents/skills-suites\n(slates.json + skills/)" as FS_Store
  database "App Local Data\n(sync-state.json)" as FS_State
  [skills CLI (user global)] as Ext_Skills
  [git (system)] as Ext_Git
  folder "Target Project\n(.agents/skills, .claude/skills, ...)" as FS_Proj
}

UI_Store --> IPC
UI_Slates --> IPC
UI_Env --> IPC
UI_Backup --> IPC

IPC --> Core_Store
IPC --> Core_Import
IPC --> Core_Slates
IPC --> Core_Sync
IPC --> Core_Env
IPC --> Core_Backup

Core_Store --> FS_Store
Core_Slates --> FS_Store
Core_Import --> FS_Store
Core_Import --> Trait_Runner
Core_Backup --> Trait_Runner
Core_Sync --> FS_State
Core_Sync --> Trait_Runner
Core_Env --> Trait_Runner

Trait_Runner --> Ext_Skills
Trait_Runner --> Ext_Git
Ext_Skills --> FS_Proj
Ext_Git --> FS_Store
@enduml
```

### 仓库目录布局（`feat/tauri` 分支）

- `crates/slate-core/`：纯 Rust 核心库，零 Tauri 依赖。
- `src-tauri/`：Tauri 2 宿主（`tauri.conf.json`、IPC 命令注册、事件推送、文件选择框、系统垃圾桶/打开目录）。
- `src/`：React + TypeScript + Tailwind + Vite 前端。
- `docs/tech-design.md`：本设计文档。

*(旧版 Swift 目录 `Slate/`、`Slate.xcodeproj/`、`SlateTests/` 在过渡期可先保留作行为对照，待 Tauri 版功能验收后清理。)*

---

## 5. 模块职责 (Components)

| 模块 | 职责与核心抽象 |
| :--- | :--- |
| **`slate-core::store`** | 扫描 `~/.agents/skills-suites`，忽略点开头目录；解析 `SKILL.md` YAML Frontmatter（`name`、`description`）；提供一级分组、重名标记、目录树构建；支持分组/技能创建、重命名、移动及移入系统回收站（`trash` crate）。 |
| **`slate-core::editor`** | 读取与原子写入技能目录内的文本文件（`SKILL.md` 及附属文件）；严格做路径规范化与越界校验（禁止跳出目标技能目录）；写入后重新解析 Frontmatter 并刷新内容哈希。 |
| **`slate-core::importer`** | 支持三种输入：本地目录、Git 仓库（`owner/repo` / HTTPS / SSH URL）、以及粘贴的 `npx skills add <source> [--skill <name>]` 指令解析。克隆至临时目录后扫描 `SKILL.md`，过滤 `.git`，检测冲突（replace/skip）并复制到目标分组。 |
| **`slate-core::slates`** | 读写 `~/.agents/skills-suites/slates.json`，保持与旧版 Swift 完全一致的 JSON 结构、大小写不敏感查重与重命名联动（`moving_folder`）。 |
| **`slate-core::cli_env`** | 探测本机 `git`、`node`、`npm` 与全局 `skills` CLI 的可用性及版本号；在 macOS 上通过 login shell 探测真实 `PATH`；封装在 UI 内一键执行 `npm install -g skills` / `npm install -g skills@latest` 并流式推送日志。 |
| **`slate-core::sync_engine`** | 维护项目绑定关系与同步快照（`sync-state.json`）；计算技能目录内容 SHA-256 指纹；生成 `SyncPlan`（`added` / `updated` / `removed` / `unchanged` / `external`）；调度 `skills add` 与 `skills remove` 并逐项更新快照。 |
| **`slate-core::backup`** | 复用现有逻辑：初始化 git 仓库、配置 SSH `origin`、汇总变更（按技能目录聚合）、执行 `commit` 与 `push`。 |
| **`src-tauri`** | 将 `slate-core` 能力暴露为 Tauri Commands；通过 Tauri Event 流式推送导入/安装/同步日志；持久化窗口状态与用户偏好设置（如自定义 `node`/`git` 路径）。 |

---

## 6. 数据模型与存储 (Data Model)

数据明确分为**可跨机 Git 同步的资产数据**与**仅限本机的同步状态数据**，避免不同机器的绝对路径污染 Git 备份仓库：

### 6.1 可备份资产目录：`~/.agents/skills-suites/`
- **保持 100% 向后兼容**：技能文件夹、一级分组文件夹、以及 `slates.json` 结构与旧版一致。
- **跨平台路径约定**：`slates.json` 中的 `skills` 数组统一使用 POSIX 正斜杠 `/` 存储相对路径（如 `"db/postgres-schema"`），Rust 在 Windows 上读写时按需转换。
- **`.gitignore` 增强**：初始化备份仓库时写入 `.DS_Store` 和 `Thumbs.db`。

### 6.2 本机同步状态：`sync-state.json`
存放在平台标准 App Data 目录（由 Tauri `app_data_dir()` 提供，**不放在 `~/.agents/skills-suites/` 内**，不参与 Git 备份）：

```json
{
  "version": 1,
  "projects": [
    {
      "id": "uuid",
      "slateKey": "backend",
      "projectPath": "/Users/alice/dev/api-server",
      "agents": ["claude-code", "cursor"],
      "syncMode": "managed",
      "lastSyncedAt": "2026-12-14T14:00:00Z",
      "syncedSkills": {
        "postgres-schema": {
          "storePath": "db/postgres-schema",
          "contentHash": "sha256:..."
        }
      }
    }
  ]
}
```

### 6.3 一致性规则
- **内容指纹（`contentHash`）**：对技能目录下所有非点开头文件按相对路径排序后计算 SHA-256（含相对路径与文件内容），用于在 Store 编辑保存后精准判断哪些关联项目需要 `~ 更新`。
- **Slate 重命名联动**：重命名 Slate 时同步更新 `sync-state.json` 中对应项目的 `slateKey`。
- **技能重命名/移动联动**：在 Store 中移动技能到其他分组时，`slates.json` 更新 `storePath`；若 `declaredName` 未变，内容指纹不变，不触发无意义重装。
- **托管同步 vs 完全镜像**：
  - `managed`（默认）：`removed = syncedSkills.keys - currentSlateDeclaredNames`（仅删除此前由本 Slate 托管写入、现已移出 Slate 的技能）；项目内其他未知技能归类为 `external` 展示但不自动删除。
  - `mirror`（可选开关）：扫描项目 `.agents/skills` 下现有目录，将所有不在当前 Slate 中的技能均纳入 `removed`。

---

## 7. 接口契约 (Interfaces)

### 7.1 `skills` CLI 调用契约（通过 `CliRunner` trait 抽象）

| 场景 | 执行命令（工作目录 `cwd = projectPath`） | 说明 |
| :--- | :--- | :--- |
| 环境检测 | `skills --version` | 返回版本号；失败则检测 `node -v` 与 `npm -v`。 |
| UI 引导安装/升级 | `npm install -g skills`（或 `skills@latest`） | 流式转发 stdout/stderr 到前端日志框，成功后重新检测。 |
| 同步新增 / 更新 | `skills add <absStoreSkillDir> -a <agent1> <agent2> ... -y` | 直接传入 Store 中单个技能目录绝对路径，利用 CLI 完成落盘与多 Agent 软链/Windows Junction。 |
| 同步删除 | `skills remove <declaredName> -a <agent1> <agent2> ... -y` | 连带清理 `.agents/skills/<name>` 及指定 Agent 目录下的软链。 |

> `[assumption]` `skills add <single-skill-dir> -a <agents...> -y` 在不同版本 CLI 中对重复安装已有技能默认执行覆盖更新；实现阶段需在当前最新版 `skills` CLI 上实测验证该参数组合与 `skills remove` 的退出码及无交互行为。

### 7.2 Tauri IPC 接口分组

- **Store & Editor**：`store_scan`、`store_create_group`、`store_rename_group`、`store_move_skill`、`store_trash_item`、`skill_file_tree`、`skill_read_file`、`skill_write_file`
- **Import**：`import_parse_input`（识别本地路径 / Git URL / `npx skills add ...`）、`import_plan`、`import_execute`
- **Slates & Sync**：`slates_list`、`slates_create`、`slates_rename`、`slates_delete`、`slates_update_skills`、`project_bind`、`project_unbind`、`project_plan_sync`、`project_execute_sync`
- **CLI Env & Settings**：`env_check`、`env_install_skills`、`settings_get`、`settings_update`
- **Backup**：`backup_status`、`backup_connect`、`backup_changes`、`backup_run`
- **Events（后端 → 前端）**：`cli:log`（流式输出安装/同步日志）、`sync:progress`（逐条 skill 同步进度）

---

## 8. 界面主流程 (UI Flows)

主导航沿用清晰的左侧边栏结构：**Store**、**Slates（列表）**、顶部/底部 **CLI 环境状态与 Settings 入口**、**Backup 入口**。

1. **CLI 环境检测与安装引导**
   - 入口：应用启动自动检测；若未安装 `skills` 或 `node`，在主窗口顶部显示不可忽略的状态横幅，也可从 Settings 进入。
   - 步骤：未装 `skills` 时点击“一键安装 `skills` CLI” → 弹出实时日志面板 → 执行 `npm install -g skills` → 完成后自动重检。
   - 成功态：横幅消失，Settings 显示 `skills vX.Y.Z` 与路径。
   - 错误态：展示完整 stderr、支持复制命令手动安装或在 Settings 指定自定义路径。

2. **Store 浏览与编辑保存**
   - 入口：左侧边栏 **Store** → 选择分组下的技能 → 右侧详情页（文件树 + 内容区）。
   - 步骤：默认显示 `SKILL.md` 渲染预览；切换至 **Edit** 模式修改文件 → 点击 **Save**（或 `Cmd/Ctrl+S`）。
   - 成功态：原子写入磁盘、刷新 Frontmatter 与哈希；若该技能被某个 Slate 引用且已同步至项目，对应 Slate 与关联项目立即显示“有更新待同步”徽标。
   - 错误态：Frontmatter 语法损坏导致 `name` 不可读时，保留文件写入并在详情页标红提示（不静默丢弃修改）；切换文件/技能时若有未保存改动弹出确认。

3. **导入技能（含 `npx skills add` 粘贴解析）**
   - 入口：Store 工具栏 **Import** 按钮。
   - 步骤：选择本地文件夹，或粘贴 `owner/repo` / Git URL / `npx skills add owner/repo --skill foo` → 选择目标分组 → 预览扫描结果与冲突（replace/skip）→ 确认导入。
   - 成功态：技能写入 Store 并刷新列表。
   - 错误态：Git 克隆失败或未找到 `SKILL.md` 时显示明确原因，不残留临时目录。

4. **Slate 项目级托管同步（增 / 改 / 删）**
   - 入口：左侧边栏选择任意 **Slate** → 主区上方管理技能列表，下方展示 **Linked Projects（关联项目）** 列表 + **Add Project / Sync** 按钮。
   - 步骤：首次点击 **Add Project** 选择项目目录并勾选目标 Agents（如 `claude-code`、`cursor`）→ 点击 **Sync** → 弹出 **Sync Preview**（清晰列出 `+ 新增`、`~ 更新`、`- 移除` 以及只读展示的 `外部技能`；可选切换 `Mirror` 镜像模式）→ 确认执行。
   - 成功态：逐项展示进度条，同步完成后更新 `sync-state.json`，项目状态变为 `Up to date`。
   - 错误态：某一项 `skills add/remove` 失败时，仅对已成功项更新快照，失败项保留原因与日志并允许直接重试（幂等）。

5. **Git 备份**
   - 入口：Settings 绑定 SSH 仓库；侧边栏底部或菜单点击 **Back Up Now**。
   - 步骤：查看按技能聚合的 `added / modified / deleted` 变更列表 → 确认提交并推送。
   - 成功态/错误态：提示已推送提交，或展示 SSH/Git 完整错误输出。

---

## 9. 核心时序流 (Sequence Flows)

### 9.1 项目级托管同步（增 / 改 / 删）

```plantuml
@startuml
actor User
participant "Slates UI" as UI
participant "Tauri IPC" as IPC
participant "sync_engine" as Sync
participant "skills CLI" as CLI
database "sync-state.json" as State

User -> UI : 点击项目 "Sync"
UI -> IPC : project_plan_sync(projectId, mirrorMode)
IPC -> Sync : 计算当前 Slate 技能哈希 & 对比快照
Sync -> State : 读取上次 syncedSkills
Sync --> UI : 返回 SyncPlan (+added, ~updated, -removed, external)

User -> UI : 确认 Sync Preview
UI -> IPC : project_execute_sync(projectId, plan)

loop 对每个 removed skill
  Sync -> CLI : skills remove <name> -a <agents...> -y (cwd=project)
  CLI --> Sync : exit status + output
  Sync -> State : 成功则从 syncedSkills 移除
  Sync --> UI : emit sync:progress
end

loop 对每个 added / updated skill
  Sync -> CLI : skills add <storeSkillDir> -a <agents...> -y (cwd=project)
  CLI --> Sync : exit status + output
  Sync -> State : 成功则写入新 contentHash
  Sync --> UI : emit sync:progress
end

Sync --> UI : 返回 SyncResult（成功/失败明细）
@enduml
```

### 9.2 启动环境检测与 UI 引导安装

```plantuml
@startuml
actor User
participant "App UI" as UI
participant "cli_env" as Env
participant "System Shell / npm" as Shell

UI -> Env : 启动调用 env_check()
Env -> Shell : 探测 PATH (macOS login shell / Win PATH) & 运行 skills --version
alt skills 已安装
  Shell --> Env : version + binary path
  Env --> UI : CliStatus::Ready
else 仅有 node/npm，无 skills
  Env --> UI : CliStatus::MissingSkills(npmPath)
  UI -> User : 展示顶部横幅与 "一键安装" 按钮
  User -> UI : 点击一键安装
  UI -> Env : env_install_skills()
  Env -> Shell : npm install -g skills (流式输出)
  Shell --> UI : emit cli:log
  Shell --> Env : exit 0
  Env -> Env : 重新 env_check()
  Env --> UI : CliStatus::Ready
else 缺少 Node.js
  Env --> UI : CliStatus::MissingNode
  UI -> User : 展示 Node.js 安装指引 + "重新检测"
end
@enduml
```

---

## 10. 故障模式与错误处理 (Failure Modes & Error Handling)

| 故障场景 | 检测方式 | 处理策略 |
| :--- | :--- | :--- |
| **macOS GUI 找不到 `node`/`skills`** | 默认进程 `PATH` 仅有 `/usr/bin:/bin` | 启动时执行用户默认 login shell（如 `zsh -lc`）提取真实 `PATH` 并缓存；同时支持 Settings 手动指定路径覆盖。 |
| **Windows 执行子进程弹出黑框** | Windows `CreateProcess` 默认创建控制台 | Rust `Command` 在 `#[cfg(windows)]` 下统一设置 `creation_flags(CREATE_NO_WINDOW)`。 |
| **批量同步中途部分失败** | 某条 `skills add/remove` 返回非 0 退出码 | **逐项提交快照**：已成功的 skill 立即写入 `sync-state.json`，失败项不更新快照并汇总错误日志；用户修正后再次点击 Sync 天然幂等续跑。 |
| **关联项目目录被外部移动或删除** | `project_plan_sync` 检查目录不存在 | 标红提示“项目目录不存在”，提供“重新定位目录”或“取消关联”。 |
| **Slate 内两技能声明同名 `name`** | `project_plan_sync` 前校验 `declaredName`（忽略大小写） | 拒绝生成同步计划并明确列出冲突的两个 Store 路径（延续旧版安全规则）。 |
| **编辑器路径越界或并发修改** | 校验写入路径 canonicalize 后必须位于该 skill 目录内 | 拒绝越界写入；写入采用“同目录临时文件 + 原子 rename”，避免崩溃导致 `SKILL.md` 写空。 |

---

## 11. 横切关注点 (Cross-Cutting Concerns)

- **安全与隐私**：100% 本地优先，无账号、无遥测；所有子进程调用使用参数数组（禁止拼装 shell 字符串防命令注入）；Git 克隆与推送继续设置 `GIT_TERMINAL_PROMPT=0` 防止后台挂起。
- **性能**：Store 扫描与目录哈希计算在 Rust 后台线程池执行，避免阻塞 UI 渲染；仅对有变更（`added`/`updated`/`removed`）的技能调用 `skills` CLI，未修改技能跳过执行，大幅降低同步耗时。
- **可观测性**：所有外部 CLI 执行（`git` / `npm` / `skills`）统一记录退出码与截断后的 stdout/stderr，在 UI 的“查看日志”折叠区可读，方便用户排查 Windows/macOS 环境问题。

---

## 12. 测试策略 (Testing Strategy)

- **`crates/slate-core` 单元测试与集成测试（`cargo test`）**：
  - 通过 `CliRunner` 和 `GitRunner` trait 注入内存 Mock，覆盖：`SyncPlan` Diff 计算（增/改/删/外部技能保留/镜像模式/部分失败幂等重试）、`npx skills add ...` 命令解析、`slates.json` 向后兼容读写、Store 扫描与 Frontmatter 解析、编辑器越界防护。
  - 在临时目录跑真实文件系统与真实 `git` 集成测试，确保 macOS 与 Windows（CI `macos-latest` + `windows-latest`）双端路径行为一致。
- **真实 CLI 冒烟验证**：在安装全局 `skills` CLI 的环境下，用临时项目目录验证 `skills add <local-dir>` 与 `skills remove <name>` 的实际目录、软链/Junction 与退出码表现。

---

## 13. 迁移与发布 (Migration & Rollout)

- **数据零迁移**：Tauri 版直接读取现有 `~/.agents/skills-suites/` 和 `slates.json`，不改变其既有字段；首次启动自动在 App Data 目录创建空的 `sync-state.json`。
- **双端分发**：通过 GitHub Actions 在 `macos-latest`（Universal `.dmg`）与 `windows-latest`（`.msi` / NSIS `.exe`）构建安装包，并接入 Tauri Updater 插件替代原有 Sparkle 更新机制。

---

## 14. 备选方案与权衡 (Alternatives Considered)

1. **在 Rust 中自行实现多 Agent 软链与 Windows Junction 逻辑（不依赖 `skills` CLI）**
   - *拒绝理由*：需要持续跟进数十个 AI Coding 工具的目录变更规范，且需自行处理 Windows Junction/Symlink 权限回退与边界问题；既然已放弃 Link 模式，直接委托给 `skills` CLI 可大幅降低维护成本并保证 100% 生态兼容。
2. **在安装包内内置锁定版本的 `skills` CLI**
   - *拒绝理由*：会与用户本机已安装的全局 `skills` 产生版本割裂，且上游新增 Agent 支持时必须等待 Slate 发版。改为探测用户本机全局 `skills` + UI 一键引导安装/升级更贴合开发者习惯。
3. **仅支持“完全镜像覆盖”同步（不维护本机 `sync-state.json`）**
   - *拒绝理由*：容易误删项目里同事或用户手动安装的外部技能。采用本机 `sync-state.json` 做托管同步（Managed Sync）既能安全支持删改同步，又不会在项目仓库里产生额外追踪文件。

---

## 15. 待确认风险与开放点 (Open Questions & Risks)

- **`skills` CLI 实测验证**：需在搭脚手架前实测当前最新版 `skills` CLI 对单技能本地目录执行 `skills add <dir> -a <agents> -y`（重复安装覆盖行为）及 `skills remove <name> -a <agents> -y` 的精确参数与输出行为。
- **支持的目标 Agent 列表维护**：前端勾选目标 Agent（如 `claude-code`、`cursor`、`codex`、`windsurf`、`gemini-cli`、`github-copilot` 等）的选项列表，首期采用内置常用列表 + 允许自定义输入 `[assumption]`，后续可考虑从 `skills` CLI 动态获取（若其提供列表命令）。
