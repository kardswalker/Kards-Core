# 批量导入训练卡牌

把 Flora 解出的卡牌 `.uasset` 和 `.uexp` 放在同一目录树下。卡牌目录、`local-data/training_cards.json` 和 `local-data/deckCodeIDsTable2.json` 应来自同一客户端版本。 如果需要从 Flora 的 JSON 导出重建卡表，可以执行下面的命令。

```powershell
python tools/training_catalog.py $floraJson $registryJson local-data/client_static_order.json local-data/training_cards.json
```

```powershell
python tools/bpir_training_batch.py $bpir $cookedCards engine/data/training-blueprints-batch.json --report target/bpir-training-batch-report.json
cargo test --locked --release --features client-data-tests
cargo build --locked --release --workspace
```

普通训练模式启动时将生成的卡包叠加到现有 Headless 卡包上。导入器只处理尚无可用定义的卡。报告按卡牌 ID 记录导入、跳过及缺失依赖。战区仍载入自己的卡包。

扩充模板时，先阅读 `bpir cpp` 输出，再核对原生事件、目标校验及实际调用参数。`bpir_training_batch_rules.json` 记录每种已验证脚本形状的代表卡和 Headless 映射。指纹匹配检查完整的生成代码，去掉注释，并仅替换图函数名和经过审核的参数。新形状需要补充对应规则，且卡牌须通过 `bpir check`。如果要验证取样模板的命中，可调用 `signature(cpp, card_id, profile)` 计算指纹，再对照报告。

## 五国 Base 补充包

将参数 `$cookedCards` 指向包含 `Britain`、`USA`、`Germany`、`Soviet` 和 `Japan` 的 `Blueprints/Cards` 目录。

```powershell
python tools/bpir_training_base.py $bpir $cookedCards engine/data/training-base.json --report target/bpir-training-base-report.json
```

报告按资产所在的 `Base` 目录统计，`existing` 代表前面的卡包已提供定义，`imported` 代表本次生成。目录外的生成物依赖单独标记。`bpir_training_base_hashes.json` 固定了已核对的脚本版本。换客户端资产后需要重新核对变化的蓝图，才能更新对应指纹。

Ki-27 NATE 的候选从 `client_static_order.json` 按顺序筛出，采用本服务的普通训练配置，启用 Oceania Storm 且卡牌黑名单为空。牌池包含符合条件的预备卡，因为这张 Ki-27 NATE 本身是预备卡。生成阶段会检查牌池中的每个定义，包括 Naval Warfare 的 5th SASEBO SNLF。

## 战火号召（Call to Arms）

Headless 后端使用新版 `training_cards.json` 中的 `CallToArms` 卡集标识选择新版卡包。旧卡表仍可用于历史回放。将新版卡表和新版 `deckCodeIDsTable2.json` 放在 `local-data/call-to-arms/` 下。运行新版 Headless 回放或 JSON 桥接时，将 `KARDS_CORE_ASSET_DIR` 指向该目录。

新版卡表来自 Flora JSON 导出和同版本 AssetRegistry。生成卡表时使用的目录清单只负责枚举卡牌。Blueprint VM 使用的是客户端实际静态注册顺序，并需要同版本的完整 KIR 和类型声明。

使用 BPIR2Cpp 和新版 Flora 原始卡牌导出再生成卡包：

```powershell
python tools/bpir_call_to_arms.py $bpir $cookedCards local-data/call-to-arms/training_cards.json local-data/call-to-arms/deckCodeIDsTable2.json engine/data/training-call-to-arms.json --baseline local-data/training_cards.json --report target/call-to-arms-report.json
cargo test --locked -p kards-core --features client-data-tests --lib call_to_arms_muster_spending_and_balance -- --ignored
```

生成器验证已审查的蓝图指纹和依赖，并逐卡报告导入状态。集结以单独的入场类型传给对局事件，历史卡包仍使用原来的入场类型。

双目标出牌的紧凑封包通过字段 `5` 携带第二个目标实例 ID。普通出牌仍可省略该字段。Headless 对两名目标同时校验，并按选择分支决定是否需要第二目标。

战火号召卡包包含客户端新增的 101 张卡牌与新版 M24 CHAFFEE。两张随机集结卡的候选成员已按新版蓝图与卡表核对，SAUCY SIXTH 和 1er SPAHIS MAROCAINS 的候选排列仍需使用新版客户端运行时顺序或实战回放校验。历史卡表的回放仍可使用原有卡包。
