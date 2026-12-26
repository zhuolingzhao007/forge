---
name: stack-database
description: 本项目 SQLite 存储层（migrations/、crates/forge-store）开发规范与配方。新增/修改数据表、迁移、查询、Storage
  方法时使用。
---

# 数据库开发规范（本项目）

## 技术栈与位置
- 框架 / 版本：SQLite + `rusqlite 0.32`（`bundled` 特性），同步 API 包在 `Mutex<Connection>` 内
- 迁移 SQL 在 `migrations/`。`crates/forge-store/src/lib.rs` 定义 `Storage`，查询按领域放在 `runs_store.rs`、`teams.rs`、`context_mode.rs`、`evolution.rs` 等模块。数据目录由 `$FORGE_DATA_DIR` 或 `--data-dir` 指定，默认 `~/.forge`。
- 测试位置与写法：`crates/forge-store/src/lib_tests.rs`（`lib.rs` 里 `#[cfg(test)] #[path = "lib_tests.rs"] mod tests;`）及同目录 `*_tests.rs`（`runs_store_tests.rs`、`teams_tests.rs` 等）；用临时文件 DB（参考现有测试），`journal_mode = WAL`、外键开启

## 本项目的写法（附真实示例）
- `crates/forge-store/src/lib.rs` 的 `MIGRATIONS` 按顺序嵌入 SQL。`Storage::open` 按 `schema_migrations` 记录跳过已执行的版本。
- SQL 风格：`CREATE TABLE IF NOT EXISTS`，时间戳为 INTEGER 毫秒（`now_millis()`），主键多为 TEXT id 或复合主键（如 `indexed_files(project_id, relative_path)`），索引命名 `idx_*`
- 示例迁移：`migrations/0022_context_mode.sql`（新建 context_sources/context_chunks + 索引）；`migrations/0021_run_threads.sql`（`ALTER TABLE runs ADD COLUMN` + 回填）
- 读取方法：`Storage` 方法返回 `Result<_, StorageError>`，可选值用 `OptionalExtension`（`.optional()?`）
- 事件表：`events` 的 `seq` 单调递增，供 `events_since` 游标分页；状态变更 + 事件用同一事务（`transition_run_with_event` / `insert_run_with_event`）
- 一致性快照参考 `forge-nsh` 的 `NshBridge::snapshot`，通过 `Storage::read_snapshot` 读取游标、项目和运行列表。CLI 的 `cmd_snapshot` 单独组装 JSON，改动时核对两端契约。
- 数据库检查：`./target/debug/forge doctor --data-dir /tmp/forge-check` 输出 `ok database: N migrations applied`

## 配方：在本项目里怎么做
### 新增一张表 / 字段
1. 新建 `migrations/NNNN_短名.sql`（不要改已有迁移文件），写 `CREATE TABLE IF NOT EXISTS` / `CREATE INDEX IF NOT EXISTS`
2. 在 `crates/forge-store/src/lib.rs` 的 `MIGRATIONS` 追加 `("NNNN_短名", include_str!("../../../migrations/NNNN_短名.sql"))`
3. 在 `Storage` 增加 record struct（`Serialize, Deserialize`）+ 读写方法
4. 在对应 `*_tests.rs` 覆盖空库初始化、旧库升级和重开，检查旧数据可读、迁移只执行一次。
5. 跑 `scripts/agent-test.sh run rust`

### 新增一个查询 / 仓储方法
1. 在 `Storage` 增加 `pub fn xxx(&self, ...) -> Result<..., StorageError>`
2. 用 `self.conn.lock()` 获取连接，事务用 `conn.transaction()?`
3. 加单测覆盖空表/有数据情况

## 禁忌与坑
- **不要修改、删除或重排已有迁移文件**。核对 `migrations/` 与 `MIGRATIONS` 的最新编号，顺延追加，保留历史空号。
- 不要用 `DROP TABLE` 或破坏性迁移；删除数据逻辑（如 `storage gc`）必须先 dry-run 且只删未被引用的记录
- 不要在持 `conn` 锁时做文件 IO / await（会死锁或阻塞）
- `Storage` 单连接 + WAL：并发写靠上层串行；不要在每个方法里另开新连接
- 新增依赖须经人工审核（rusqlite 已声明，不要随意引入 ORM/异步 DB 库）

## 关键实践（该技术栈容易出错的点，≤ 8 条）
- 迁移必须幂等（`IF NOT EXISTS`），因为迁移逻辑可能在新旧库上重复检查
- 给事件/游标列建索引（如 `events(seq)`），避免快照与分页全表扫描
- `PRAGMA foreign_keys = ON` 与 `PRAGMA journal_mode = WAL` 在连接初始化时设置
- 时间一律 `now_millis()`（i64），不要用浮点或本地时间字符串
- JSON payload 用 TEXT 列存 `serde_json` 字符串（如 `events.payload_json`）
- 迁移版本统计与 `forge doctor` 输出保持一致，新增迁移后验证 "N migrations applied"
- 测试用临时 DB 文件并清理；不要碰 `~/.forge` 真实数据

## 经验规则（由 /retro 根据实际运行自动追加，每条注明日期和依据）
