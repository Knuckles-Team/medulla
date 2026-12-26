//! White-box tests of `medulla_server_request_context::knob_config`.

use medulla_attached_source_types::allowed_files::FOREIGN_DUCKDB_ALLOWED_ROOTS;
use medulla_attached_source_types::allowed_files::FOREIGN_SQLITE_ALLOWED_ROOTS;
use medulla_method_contract::contract::ServerErrorCode;
use medulla_server_request_context::knob_config::test_access::resolve_all;
use medulla_server_request_context::knob_config::*;

mod tests {
    use super::*;

    // spec: MEDULLA-OBSERVE-R011
    #[test]
    fn observe_knobs_have_defaults_bounds_and_units() {
        // name, default, minimum, maximum, unit, class: the rows of data-model.md.
        let expect: [(&str, KnobValue, KnobValue, KnobValue, &str, KnobClass); 11] = [
            (
                "observe.task_stall_after_ms",
                KnobValue::U64(60_000),
                KnobValue::U64(100),
                KnobValue::U64(3_600_000),
                "ms",
                KnobClass::Tunable,
            ),
            (
                "observe.stall_check_interval_ms",
                KnobValue::U64(5_000),
                KnobValue::U64(50),
                KnobValue::U64(60_000),
                "ms",
                KnobClass::Tunable,
            ),
            (
                "observe.health_deadline_ms",
                KnobValue::U64(2_000),
                KnobValue::U64(100),
                KnobValue::U64(30_000),
                "ms",
                KnobClass::Tunable,
            ),
            (
                "observe.event_ring_capacity",
                KnobValue::U64(4_096),
                KnobValue::U64(256),
                KnobValue::U64(65_536),
                "events",
                KnobClass::Tunable,
            ),
            (
                "observe.task_registry_capacity",
                KnobValue::U64(4_096),
                KnobValue::U64(64),
                KnobValue::U64(65_536),
                "tasks",
                KnobClass::Tunable,
            ),
            (
                "observe.progress_idle_limit",
                KnobValue::U64(2),
                KnobValue::U64(1),
                KnobValue::U64(100),
                "iterations",
                KnobClass::Tunable,
            ),
            (
                "observe.worker_spin_busy_ratio",
                KnobValue::F64(0.9),
                KnobValue::F64(0.5),
                KnobValue::F64(1.0),
                "ratio",
                KnobClass::Tunable,
            ),
            (
                "observe.lock_hold_warn_ms",
                KnobValue::U64(5_000),
                KnobValue::U64(100),
                KnobValue::U64(600_000),
                "ms",
                KnobClass::Tunable,
            ),
            (
                "observe.startup_reports_kept",
                KnobValue::U64(8),
                KnobValue::U64(1),
                KnobValue::U64(64),
                "reports",
                KnobClass::Tunable,
            ),
            (
                "observe.profile_hz",
                KnobValue::U64(99),
                KnobValue::U64(10),
                KnobValue::U64(1_000),
                "Hz",
                KnobClass::Tunable,
            ),
            (
                "observe.profile_max_seconds",
                KnobValue::U64(60),
                KnobValue::U64(60),
                KnobValue::U64(60),
                "s",
                KnobClass::Fixed,
            ),
        ];
        for (name, default, min, max, unit, class) in expect {
            let spec = KNOB_TABLE
                .iter()
                .find(|spec| spec.name == name)
                .unwrap_or_else(|| panic!("{name} is not a row of the knob table"));
            assert_eq!(spec.default, default, "{name} default");
            assert_eq!(spec.min, min, "{name} minimum");
            assert_eq!(spec.max, max, "{name} maximum");
            assert_eq!(spec.unit, unit, "{name} unit");
            assert_eq!(spec.class, class, "{name} class");
        }
        // Every row of the observe group is one the data model lists.
        let observe_rows = KNOB_TABLE
            .iter()
            .filter(|spec| spec.name.starts_with("observe."))
            .count();
        assert_eq!(observe_rows, expect.len());
        // The defaults of the registries match the knob defaults, so a registry that never
        // saw the server's knobs runs as documented.
        assert_eq!(
            medulla_observe::settings::DEFAULT_TASK_STALL_AFTER_MS,
            60_000
        );
        assert_eq!(medulla_observe::settings::DEFAULT_HEALTH_DEADLINE_MS, 2_000);
        assert_eq!(medulla_observe::events::DEFAULT_EVENT_RING_CAPACITY, 4_096);
        // A bound is enforced: a value below the minimum is refused with the knob's name.
        let refused = resolve_all(
            &[("observe.event_ring_capacity".to_string(), "255".to_string())],
            &|_| None,
        )
        .expect_err("a value under the minimum is refused");
        assert_eq!(refused.knob, "observe.event_ring_capacity");
    }

    // spec: MEDULLA-DURABLE-KERNEL-R085.7
    #[test]
    fn memory_sync_retention_knobs_register() {
        let expect = [
            (
                "memory_sync.history_retention_s",
                2_592_000,
                3_600,
                31_536_000,
                "seconds",
            ),
            (
                "memory_sync.max_revisions_per_doc",
                64,
                1,
                4_096,
                "revisions",
            ),
            (
                "memory_sync.capacity_bytes",
                1_073_741_824,
                1_048_576,
                1_099_511_627_776,
                "bytes",
            ),
        ];
        for (name, default, min, max, unit) in expect {
            let spec = KNOB_TABLE
                .iter()
                .find(|spec| spec.name == name)
                .unwrap_or_else(|| panic!("{name} is registered"));
            assert_eq!(spec.default, KnobValue::U64(default));
            assert_eq!(spec.min, KnobValue::U64(min));
            assert_eq!(spec.max, KnobValue::U64(max));
            assert_eq!(spec.unit, unit);
            assert_eq!(spec.class, KnobClass::Tunable);
        }
        let none = |_: &str| None;
        let loaded = load_knobs(&[], none).unwrap();
        assert_eq!(loaded.memory_sync_max_revisions_per_doc, 64);
        let args = vec!["memory_sync.max_revisions_per_doc=4097".to_string()];
        assert!(
            load_knobs(&args, none).is_err(),
            "above the bound refuses at startup"
        );
        let config = memory_sync_config();
        assert_eq!(config.validate(), Ok(()));
    }

    // spec: MEDULLA-FEDERATED-QUERY-R756.1
    #[test]
    fn semantic_worker_knobs_default_and_refuse_out_of_range() {
        let none = |_: &str| None;
        let loaded = load_knobs(&[], none).unwrap();
        assert!(loaded.semantic_worker_enabled);
        assert_eq!(loaded.semantic_worker_concurrency, 2);
        assert_eq!(loaded.semantic_worker_batch_cap, 16);
        assert_eq!(loaded.semantic_worker_lease_ms, 60_000);
        assert_eq!(loaded.semantic_worker_stage_timeout_ms, 120_000);
        for (name, unit, bad) in [
            ("semantic_worker.concurrency", "bindings", "17"),
            ("semantic_worker.batch_cap", "leases", "257"),
            ("semantic_worker.lease_ms", "ms", "999"),
            ("semantic_worker.stage_timeout_ms", "ms", "3600001"),
        ] {
            let spec = KNOB_TABLE
                .iter()
                .find(|spec| spec.name == name)
                .unwrap_or_else(|| panic!("{name} is registered"));
            assert_eq!(spec.unit, unit);
            assert_eq!(spec.class, KnobClass::Tunable);
            let refused = load_knobs(&[format!("{name}={bad}")], none)
                .expect_err("an out-of-range value refuses boot");
            assert_eq!(refused.knob, name);
            assert!(
                refused.to_string().contains("KNOB_OUT_OF_RANGE"),
                "{name}: {refused}"
            );
        }
        let off = load_knobs(&["semantic_worker.enabled=false".to_string()], none).unwrap();
        assert!(!off.semantic_worker_enabled);
    }

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R038.2.2.3
    #[test]
    fn acceleration_watermark_ttl_knob_default_and_range() {
        let spec = KNOB_TABLE
            .iter()
            .find(|spec| spec.name == "acceleration.watermark_ttl_ms")
            .expect("the watermark knob is registered");
        assert_eq!(spec.default, KnobValue::U64(300_000));
        assert_eq!(spec.min, KnobValue::U64(1_000));
        assert_eq!(spec.max, KnobValue::U64(86_400_000));
        assert_eq!(spec.unit, "ms");
        assert_eq!(spec.class, KnobClass::Tunable);
        let none = |_: &str| None;
        assert_eq!(
            load_knobs(&[], none).unwrap().acceleration_watermark_ttl_ms,
            300_000
        );
        let below = vec!["acceleration.watermark_ttl_ms=999".to_string()];
        assert!(
            load_knobs(&below, none).is_err(),
            "below the range refuses at startup"
        );
    }

    // spec: MEDULLA-DECISION-ENGINE-R036.105.2
    #[test]
    fn decision_deadline_knob_bounds() {
        let spec = KNOB_TABLE
            .iter()
            .find(|spec| spec.name == "xshard.decision_deadline_ms")
            .expect("the decision deadline is a registry knob");
        assert_eq!(spec.default, KnobValue::U64(30_000));
        assert_eq!(spec.min, KnobValue::U64(1_000));
        assert_eq!(spec.max, KnobValue::U64(600_000));
        assert_eq!(spec.unit, "ms");
        assert_eq!(spec.class, KnobClass::Tunable);
        let none = |_: &str| None;
        assert_eq!(
            load_knobs(&[], none).unwrap().xshard_decision_deadline_ms,
            30_000
        );
        for (value, expected) in [("1000", 1_000), ("600000", 600_000), ("45000", 45_000)] {
            let args = vec![format!("xshard.decision_deadline_ms={value}")];
            assert_eq!(
                load_knobs(&args, none).unwrap().xshard_decision_deadline_ms,
                expected
            );
        }
        // A value outside the range refuses at startup, naming the knob.
        for value in ["999", "600001", "0"] {
            let args = vec![format!("xshard.decision_deadline_ms={value}")];
            let refusal = load_knobs(&args, none).unwrap_err();
            assert_eq!(refusal.code, ServerErrorCode::KnobOutOfRange);
            assert_eq!(refusal.knob, "xshard.decision_deadline_ms");
        }
        let refusal =
            load_knobs(&["xshard.decision_deadline_ms=soon".to_string()], none).unwrap_err();
        assert_eq!(refusal.code, ServerErrorCode::KnobInvalid);
    }
}

mod scheduler_knob_tests {
    use super::*;

    #[test]
    fn scheduler_policy_is_built_from_resolved_knobs() {
        let args = vec![
            ("scheduler.task_lease_ms".to_string(), "90000".to_string()),
            ("scheduler.worker_ttl_ms".to_string(), "45000".to_string()),
            ("scheduler.analytics_slots".to_string(), "3".to_string()),
            ("scheduler.general_lane_floor".to_string(), "2".to_string()),
        ];
        let resolved = resolve_all(&args, &|_| None).expect("knobs resolve");
        let config = scheduler_config_from(&resolved).expect("policy validates");
        assert_eq!(config.task_lease_ms, 90_000);
        assert_eq!(config.worker_ttl_ms, 45_000);
        assert_eq!(config.analytics_slots, 3);
        assert_eq!(config.lane_floors.get("general"), Some(&2));
        assert!(!config.lane_floors.contains_key("hydration"));
        assert_eq!(config.retry_after_ms, 250);
    }

    // spec: MEDULLA-DURABLE-KERNEL-R082.9
    #[test]
    fn analytics_lease_and_poll_knobs_reach_the_scheduler_policy() {
        let env = |name: &str| match name {
            "MEDULLA_SCHEDULER_ANALYTICS_LEASE_MS" => Some("9000".to_string()),
            "MEDULLA_SCHEDULER_ANALYTICS_POLL_MS" => Some("75".to_string()),
            _ => None,
        };
        let resolved = resolve_all(&[], &env).expect("knobs resolve");
        let config = scheduler_config_from(&resolved).expect("policy validates");
        assert_eq!(config.analytics_lease_ms, 9_000);
        assert_eq!(config.analytics_poll_ms, 75);

        let defaults = scheduler_config_from(&KnobConfig::default()).expect("defaults validate");
        assert_eq!(defaults.analytics_lease_ms, 60_000);
        assert_eq!(defaults.analytics_poll_ms, 250);

        let refused = resolve_all(&[], &|name: &str| {
            (name == "MEDULLA_SCHEDULER_ANALYTICS_LEASE_MS").then(|| "300001".to_string())
        })
        .expect_err("out of range refuses");
        assert_eq!(refused.code, ServerErrorCode::KnobOutOfRange);
        assert_eq!(refused.knob, "scheduler.analytics_lease_ms");
    }

    #[test]
    fn scheduler_knobs_refuse_out_of_range_values() {
        for (name, bad) in [
            ("scheduler.task_lease_ms", "4999"),
            ("scheduler.retry_after_ms", "49"),
            ("scheduler.worker_ttl_ms", "999"),
            ("scheduler.analytics_slots", "33"),
        ] {
            let args = vec![(name.to_string(), bad.to_string())];
            let refusal = resolve_all(&args, &|_| None).expect_err("out of range refuses");
            assert_eq!(refusal.knob, name);
        }
    }

    #[test]
    fn default_scheduler_policy_is_valid() {
        scheduler_config_from(&KnobConfig::default()).expect("defaults validate");
    }

    // spec: MEDULLA-DURABLE-KERNEL-R871
    #[test]
    fn batch_max_operations_knob_bounds() {
        let spec = KNOB_TABLE
            .iter()
            .find(|spec| spec.name == "batch.max_operations")
            .expect("the batch operation cap is a registry knob");
        assert_eq!(spec.default, KnobValue::U64(64));
        assert_eq!(spec.min, KnobValue::U64(1));
        assert_eq!(spec.max, KnobValue::U64(1024));
        assert_eq!(spec.unit, "operations");
        assert_eq!(spec.class, KnobClass::Tunable);
        let none = |_: &str| None;
        assert_eq!(load_knobs(&[], none).unwrap().batch_max_operations, 64);
        for (value, expected) in [("1", 1), ("1024", 1024), ("8", 8)] {
            let args = vec![format!("batch.max_operations={value}")];
            assert_eq!(
                load_knobs(&args, none).unwrap().batch_max_operations,
                expected
            );
        }
        for value in ["0", "1025"] {
            let args = vec![format!("batch.max_operations={value}")];
            let refusal = load_knobs(&args, none).unwrap_err();
            assert_eq!(refusal.code, ServerErrorCode::KnobOutOfRange);
            assert_eq!(refusal.knob, "batch.max_operations");
        }
    }
}

mod root_list_tests {
    use super::*;

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R020.2.2
    #[test]
    fn each_root_list_key_reads_its_own_cli_value_and_environment_name() {
        let args = vec!["foreign.duckdb.allowed_roots=/data/a:/data/b".to_string()];
        let duck = load_allowed_roots(FOREIGN_DUCKDB_ALLOWED_ROOTS, &args, |_| None).unwrap();
        assert_eq!(duck.len(), 2);
        // The other key does not see this key's value.
        let sqlite = load_allowed_roots(FOREIGN_SQLITE_ALLOWED_ROOTS, &args, |_| None).unwrap();
        assert!(sqlite.is_empty());
        let from_env = load_allowed_roots(FOREIGN_DUCKDB_ALLOWED_ROOTS, &[], |name| {
            (name == "MEDULLA_FOREIGN_DUCKDB_ALLOWED_ROOTS").then(|| "/data/c".to_string())
        })
        .unwrap();
        assert_eq!(from_env, vec![std::path::PathBuf::from("/data/c")]);
        let relative = vec!["foreign.duckdb.allowed_roots=data/a".to_string()];
        assert!(load_allowed_roots(FOREIGN_DUCKDB_ALLOWED_ROOTS, &relative, |_| None).is_err());
    }

    // spec: MEDULLA-FEDERATED-QUERY-R043.3
    #[test]
    fn the_ports_of_remote_engines_come_from_the_setting() {
        let args = vec!["foreign.engine.allowed_ports=7001,7002".to_string()];
        assert!(load_knobs(&args, |_| None).is_ok(), "the name is known");
        let ports = load_remote_engine_ports(&args, |_| None).unwrap();
        assert_eq!(ports.into_iter().collect::<Vec<_>>(), [7001, 7002]);
        assert!(load_remote_engine_ports(&[], |_| None).unwrap().is_empty());
        let from_env = load_remote_engine_ports(&[], |name| {
            (name == "MEDULLA_FOREIGN_ENGINE_ALLOWED_PORTS").then(|| "7003".to_string())
        })
        .unwrap();
        assert_eq!(from_env.into_iter().collect::<Vec<_>>(), [7003]);
        let wrong = vec!["foreign.engine.allowed_ports=all".to_string()];
        assert!(load_remote_engine_ports(&wrong, |_| None).is_err());
    }

    // spec: MEDULLA-FEDERATED-QUERY-R043.4
    #[test]
    fn the_credentials_of_sources_come_from_the_setting() {
        let args = vec!["foreign.clickhouse.credentials=acme/LOGIN@h:1,acme/B@h:2".to_string()];
        assert!(load_knobs(&args, |_| None).is_ok(), "the name is known");
        assert_eq!(load_source_credentials(&args, |_| None).unwrap().len(), 2);
        assert!(load_source_credentials(&[], |_| None).unwrap().is_empty());
        let from_env = load_source_credentials(&[], |name| {
            (name == "MEDULLA_FOREIGN_CLICKHOUSE_CREDENTIALS").then(|| "acme/LOGIN@h:1".into())
        });
        assert_eq!(from_env.unwrap().len(), 1);
        let wrong = vec!["foreign.clickhouse.credentials=LOGIN".to_string()];
        assert!(load_source_credentials(&wrong, |_| None).is_err());
    }

    #[test]
    fn an_unknown_root_list_key_has_no_roots() {
        install_allowed_roots("foreign.other.allowed_roots", vec!["/x".into()]);
        assert!(allowed_roots("foreign.other.allowed_roots").is_empty());
    }
}

mod promotion_knob_tests {
    use super::*;

    // spec: MEDULLA-DURABLE-KERNEL-R083.9.5
    #[test]
    fn promotion_knobs_have_defaults_and_bounds() {
        // name, default, minimum, maximum, unit: the rows of contracts/knob-table.md.
        let expect: [(&str, KnobValue, KnobValue, KnobValue, &str); 9] = [
            (
                "kvcache.promote_ema_alpha",
                KnobValue::F64(0.5),
                KnobValue::F64(0.05),
                KnobValue::F64(1.0),
                "ratio",
            ),
            (
                "kvcache.promote_hysteresis",
                KnobValue::F64(0.1),
                KnobValue::F64(0.0),
                KnobValue::F64(1.0),
                "ratio",
            ),
            (
                "kvcache.promote_neighbor_radius",
                KnobValue::U64(1),
                KnobValue::U64(0),
                KnobValue::U64(8),
                "blocks",
            ),
            (
                "kvcache.promote_sink_blocks",
                KnobValue::U64(1),
                KnobValue::U64(0),
                KnobValue::U64(8),
                "blocks",
            ),
            (
                "kvcache.promote_recent_blocks",
                KnobValue::U64(2),
                KnobValue::U64(0),
                KnobValue::U64(64),
                "blocks",
            ),
            (
                "kvcache.attention_report_max_blocks",
                KnobValue::U64(65_536),
                KnobValue::U64(1),
                KnobValue::U64(1_048_576),
                "blocks",
            ),
            (
                "kvcache.attention_sessions_max",
                KnobValue::U64(64),
                KnobValue::U64(1),
                KnobValue::U64(4_096),
                "sessions",
            ),
            (
                "kvcache.attention_session_idle_ms",
                KnobValue::U64(600_000),
                KnobValue::U64(1_000),
                KnobValue::U64(86_400_000),
                "ms",
            ),
            (
                "kvcache.session_max_bytes",
                KnobValue::U64(103_079_215_104),
                KnobValue::U64(67_108_864),
                KnobValue::U64(1_099_511_627_776),
                "bytes",
            ),
        ];
        for (name, default, min, max, unit) in expect {
            let spec = KNOB_TABLE
                .iter()
                .find(|spec| spec.name == name)
                .unwrap_or_else(|| panic!("{name} is not a row of the knob table"));
            assert_eq!(spec.default, default, "{name} default");
            assert_eq!(spec.min, min, "{name} minimum");
            assert_eq!(spec.max, max, "{name} maximum");
            assert_eq!(spec.unit, unit, "{name} unit");
            assert_eq!(spec.class, KnobClass::Tunable, "{name} class");
        }
        // An out-of-range value refuses startup, and the defaults load unchanged.
        let refused = resolve_all(
            &[("kvcache.promote_ema_alpha".to_string(), "0.01".to_string())],
            &|_| None,
        );
        assert!(refused.is_err());
        let loaded = resolve_all(&[], &|_| None).unwrap();
        assert_eq!(loaded.kvcache_promote_sink_blocks, 1);
        assert_eq!(loaded.kvcache_session_max_bytes, 103_079_215_104);
    }
}

mod entity_link_knob_tests {
    use super::*;

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R030.5
    #[test]
    fn resolution_knobs_default_and_refuse_a_disordered_pair() {
        let none = |_: &str| None;
        let loaded = load_knobs(&[], none).unwrap();
        assert_eq!(loaded.entity_link_candidate_k, 20);
        assert_eq!(loaded.entity_link_auto_link_min, 0.98);
        assert_eq!(resolution_knobs_from(&loaded).validate(), Ok(()));
        for (name, bad) in [
            ("entity_link.candidate_k", "201"),
            ("entity_link.auto_link_min", "0.89"),
        ] {
            let refusal = load_knobs(&[format!("{name}={bad}")], none).unwrap_err();
            assert_eq!(refusal.code, ServerErrorCode::KnobOutOfRange);
            assert_eq!(refusal.knob, name);
        }
        // Valid alone, refused together: an auto-link below the match threshold.
        let args = vec!["entity_link.auto_link_min=0.92".to_string()];
        let refusal = load_knobs(&args, none).unwrap_err();
        assert_eq!(refusal.code, ServerErrorCode::KnobInvalid);
        assert_eq!(refusal.knob, "entity_link.auto_link_min");
    }
}
