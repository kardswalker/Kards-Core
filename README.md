# Kards-Core

从 fyserver-Axum r126 拆出的离线 Rust 对局库。它提供规则与状态推进、AI 动作选择、协议动作镜像、历史对局校验，以及独立的 Blueprint VM。

| 目录 | 用途 |
| --- | --- |
| `engine/` | Headless 规则、卡牌效果定义、战斗与选择结算、AI |
| `rng/` | 对局使用的确定性随机流 |
| `kards_core/` | Blueprint/KIR 解释器、宿主函数和 VM 对局会话 |
| `src/` | 对外 Rust API、协议镜像、离线回放和标准输入输出适配器 |
| `tools/` | 本地数据导入、BPIR2Cpp 卡牌转换、回放准备和汇总 |

## 构建与测试

需要 Rust stable 和 Cargo。导入与回放准备脚本需要 Python 3.10 或以上。

```sh
cargo build --release --locked --workspace
cargo test --locked --workspace
```

构建和默认测试可以在没有客户端数据的检出目录中执行。项目不依赖 Axum、SQLite 或正在运行的游戏客户端。

## 本地客户端数据

从现有的 fyserver-Axum 工作目录导入与 r126 相配套的数据：

```sh
python tools/import_client_data.py <fyserver-Axum目录>
```

默认从 `local-data/` 读取数据。Rust API 可使用 `ClientData::new(path)` 指定其他路径，CLI 可通过 `KARDS_CORE_ASSET_DIR` 指定。Headless 普通对局需要 `training_cards.json` 和 `deckCodeIDsTable2.json`。Blueprint VM 还需要 `training.kir`、`classvars.json` 和 `client_static_order.json`。BPIR 导入器从仓库的 `local-data/` 读取数据，部分候选池还使用 `client_static_order_runtime.json`。数据应来自同一个客户端版本。

导入后可以执行 r126 的卡牌与协议回归测试：

```sh
cargo test --release --locked --workspace --features client-data-tests
```

## 回放验证

```sh
python tools/prepare_pvp_replay.py <matches.jsonl.xz> target/replay
cargo run --release --locked -- replay target/replay
python tools/summarize_pvp_replay.py target/replay
```

回放覆盖 `classic`、`unranked`、`draft`、`unlocking`。准备脚本只读取原始导出文件。回放逐场生成 `results.jsonl`，记录首个偏差和各检查点的人机接手结果。可在 `replay` 命令的目录参数后加 `--trace-weather` 输出天气候选诊断。

## Rust 集成

依赖名为 `kards-core`，代码中使用 `kards_match_core`。

- `rules::Core` 接受卡牌定义并提供 `new_game`、`legal`、`apply`、`think`。
- `ai::Ai::load_training` 加载普通对局规则。用 `ai::Mirror::new_training` 从起始牌序构建镜像，再用 `accept` 同步动作、`plan` 计算下一条动作。
- `blueprint::BlueprintBackend` 从本地 KIR 与客户端表构建独立的 Blueprint VM 会话。可选 Python 扩展构建命令为 `cargo build --locked -p kards_core --features python`。Python 入口从 `KARDS_CORE_ASSET_DIR` 或卡表文件所在目录读取 VM 类型声明与静态卡序。
- `kards-core afk-bridge` 提供每行一条 JSON 请求和响应的本地进程接口。操作包括 `ready`、`init`、`decode`、`apply`、`plan`。兼容参数 `--afk-bridge`。

卡牌转换见 [批量导入说明](docs/training-blueprint-batch.md)。

## 许可与来源

规则引擎保留从 HeadlessKardsClient 移植的实现，Blueprint VM 保留 Rust 解释器和宿主实现，整合代码源自 fyserver-Axum。随迁代码沿用 [fyserver Noncommercial Source License 1.0.0](LICENSE)。初始仓库的 MIT 文本存档于 [LICENSES](LICENSES/initial-repository-MIT.txt)。

上游第三方权利声明：

> `library/`、`config/` 里的游戏数据版权归原权利人。

本地客户端导出数据归原权利人。客户端文件、游戏资源、提取的 KIR、对局日志、数据库和构建产物保存在仓库之外或 Git 忽略目录内。
