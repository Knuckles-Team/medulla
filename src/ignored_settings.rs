//! Settings that this build reads nowhere, because the code that reads them is behind a feature
//! that is not compiled in (MEDULLA-ENGINE-PARITY-R016.1).
//!
//! The service checks [`IGNORED`] once at its start. A setting refuses the start where the
//! operator would be wrong about where the data lies, because a backup of that place is empty.
//! Every other set setting is named in one warning, which `Health` repeats.
//!
//! `tests/test_ignored_settings.py` derives the variables of the release build from the sources
//! and fails when this table differs from them.

use medulla_server_api_knob_config::knob_config::KnobConfig;

/// The settings one missing feature leaves without effect.
struct Ignored {
    names: &'static [&'static str],
    /// Whether this build reads them.
    built: bool,
    feature: &'static str,
    refuses: bool,
    /// What is really the case in a build without the feature.
    reality: &'static str,
}

const IGNORED: &[Ignored] = &[
    Ignored {
        names: &[
            "MEDULLA_ARCHIVE_BACKEND",
            "MEDULLA_ARCHIVE_SEGMENT_BYTES",
            "MEDULLA_ARCHIVE_RETAIN_S",
            "MEDULLA_ARCHIVE_INTERVAL_S",
        ],
        built: cfg!(feature = "object-store"),
        feature: "object-store",
        refuses: true,
        reality: "nothing is archived, so a restore brings back a store backup and nothing later \
                  (docs/deployment.md, docs/operations/runbook.md section 4)",
    },
    Ignored {
        names: &["MEDULLA_BLOB_S3_BUCKET", "MEDULLA_BLOB_S3_PREFIX"],
        built: cfg!(feature = "blob-s3"),
        feature: "blob-s3",
        refuses: true,
        reality: "blobs are files in the data directory, so a backup of the bucket holds none",
    },
    Ignored {
        names: &["MEDULLA_COLD_S3_PREFIX"],
        built: cfg!(feature = "cold-tier-s3"),
        feature: "cold-tier-s3",
        refuses: true,
        reality: "idle graphs stay in the data directory, so a backup of the bucket holds none",
    },
    Ignored {
        names: &[
            "MEDULLA_CDC_KAFKA_BROKERS",
            "MEDULLA_CDC_KAFKA_TOPIC_PREFIX",
            "MEDULLA_CDC_KAFKA_SECURITY_PROTOCOL",
            "MEDULLA_CDC_KAFKA_SASL_MECHANISM",
            "MEDULLA_CDC_KAFKA_SASL_USERNAME",
            "MEDULLA_CDC_KAFKA_SASL_PASSWORD",
        ],
        built: cfg!(feature = "cdc-kafka"),
        feature: "cdc-kafka",
        refuses: false,
        reality: "no change is published to Kafka",
    },
    Ignored {
        names: &[
            "MEDULLA_LINEAGE_KAFKA_BROKERS",
            "MEDULLA_LINEAGE_KAFKA_SECURITY_PROTOCOL",
            "MEDULLA_LINEAGE_KAFKA_SASL_MECHANISM",
            "MEDULLA_LINEAGE_KAFKA_SASL_USERNAME",
            "MEDULLA_LINEAGE_KAFKA_SASL_PASSWORD",
        ],
        built: cfg!(feature = "lineage-transport-kafka"),
        feature: "lineage-transport-kafka",
        refuses: false,
        reality: "no lineage event is sent to Kafka",
    },
    Ignored {
        names: &["MEDULLA_FEDERATION_OPENSEARCH_URL"],
        built: cfg!(feature = "federation-opensearch"),
        feature: "federation-opensearch",
        refuses: false,
        reality: "no query reaches OpenSearch",
    },
    Ignored {
        names: &["MEDULLA_FUSEKI_HEALTH_CHECK_ENDPOINT"],
        built: cfg!(feature = "sparql-fuseki"),
        feature: "sparql-fuseki",
        refuses: false,
        reality: "no Fuseki endpoint is checked",
    },
    Ignored {
        names: &["MEDULLA_EXEC_THREADS", "MEDULLA_EXEC_SPILL_MB"],
        built: cfg!(feature = "par-runtime"),
        feature: "par-runtime",
        refuses: false,
        reality: "queries run on one thread and spill nothing",
    },
    Ignored {
        names: &["MEDULLA_ANN_DEVICE", "MEDULLA_TENSOR_DEVICE"],
        built: cfg!(feature = "gpu-cuda"),
        feature: "gpu-cuda",
        refuses: false,
        reality: "no GPU is used",
    },
    Ignored {
        names: &["MEDULLA_ASR_MAX_THREADS"],
        built: cfg!(feature = "asr-whisper"),
        feature: "asr-whisper",
        refuses: false,
        reality: "no speech is transcribed",
    },
    Ignored {
        names: &[
            "MEDULLA_ROSBRIDGE_URL",
            "MEDULLA_ROS_GRAPH",
            "MEDULLA_ROS_IN_TOPIC",
            "MEDULLA_ROS_OUT_TOPIC",
            "MEDULLA_ROS_DDS_DOMAIN",
        ],
        built: cfg!(any(
            feature = "ros2-bridge",
            feature = "ros2-dds",
            feature = "ros2-rmw"
        )),
        feature: "ros2-bridge",
        refuses: false,
        reality: "no change is exchanged with ROS",
    },
];

/// The code of a refusal that only another build can answer differently.
pub(crate) const FEATURE_NOT_IN_BUILD: &str = "FEATURE_NOT_IN_BUILD";

/// The optional features this build has: those whose settings or commands it would refuse or
/// leave without effect.
pub(crate) fn optional_features() -> impl Iterator<Item = &'static str> {
    IGNORED
        .iter()
        .map(|ignored| (ignored.feature, ignored.built))
        .chain([("graph-copy", cfg!(feature = "graph-copy"))])
        .filter_map(|(feature, built)| built.then_some(feature))
}

/// What the set settings of this process mean for its start.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Findings {
    pub(crate) refusal: Option<String>,
    pub(crate) warning: Option<String>,
}

/// Judge the environment and the knobs against [`IGNORED`]. An archive knob also counts when
/// `--knob` moved it from its default.
pub(crate) fn check(env: impl Fn(&str) -> Option<String>, knobs: &KnobConfig) -> Findings {
    let defaults = KnobConfig::default();
    let moved = [
        (
            "MEDULLA_ARCHIVE_SEGMENT_BYTES",
            knobs.archive_segment_bytes != defaults.archive_segment_bytes,
        ),
        (
            "MEDULLA_ARCHIVE_RETAIN_S",
            knobs.archive_retain_s != defaults.archive_retain_s,
        ),
        (
            "MEDULLA_ARCHIVE_INTERVAL_S",
            knobs.archive_interval_s != defaults.archive_interval_s,
        ),
    ];
    let is_set = |name: &str| {
        env(name).is_some_and(|value| !value.trim().is_empty()) || moved.contains(&(name, true))
    };
    let (mut refused, mut warned) = (Vec::new(), Vec::new());
    for ignored in IGNORED.iter().filter(|ignored| !ignored.built) {
        let set: Vec<&str> = ignored
            .names
            .iter()
            .copied()
            .filter(|name| is_set(name))
            .collect();
        if set.is_empty() {
            continue;
        }
        let sentence = format!(
            "{} set, but {}: this build has no `{}` feature",
            set.join(", "),
            ignored.reality,
            ignored.feature
        );
        if ignored.refuses {
            refused.push(sentence);
        } else {
            warned.push(sentence);
        }
    }
    Findings {
        refusal: (!refused.is_empty()).then(|| {
            format!(
                "{FEATURE_NOT_IN_BUILD}: {}. Remove the setting, or run a build with the feature",
                refused.join("; ")
            )
        }),
        warning: (!warned.is_empty())
            .then(|| format!("settings without effect: {}", warned.join("; "))),
    }
}

#[cfg(test)]
mod tests {
    use super::{check, Findings, IGNORED};
    use medulla_server_api_knob_config::knob_config::KnobConfig;

    #[test]
    fn nothing_set_is_nothing_found() {
        let defaults = KnobConfig::default();
        assert_eq!(check(|_| None, &defaults), Findings::default());
        assert_eq!(
            check(|_| Some(" ".to_string()), &defaults),
            Findings::default()
        );
    }

    #[test]
    fn a_missing_feature_refuses_where_the_data_would_lie_elsewhere_and_warns_otherwise() {
        let defaults = KnobConfig::default();
        for ignored in IGNORED.iter().filter(|ignored| !ignored.built) {
            for &name in ignored.names {
                let env = |asked: &str| (asked == name).then(|| "1".to_string());
                let found = check(env, &defaults);
                let (said, silent) = if ignored.refuses {
                    (found.refusal, found.warning)
                } else {
                    (found.warning, found.refusal)
                };
                let said = said.expect(name);
                assert!(said.contains(name), "{name}: {said}");
                let coded = said.starts_with("FEATURE_NOT_IN_BUILD: ");
                assert_eq!(coded, ignored.refuses, "{name}: {said}");
                assert!(silent.is_none(), "{name}");
            }
        }
    }

    #[cfg(not(feature = "object-store"))]
    #[test]
    fn an_archive_knob_on_the_command_line_refuses() {
        let option = ["archive.retain_s=3600".to_string()];
        let moved = medulla_server_api_knob_config::knob_config::load_knobs(&option, |_| None)
            .expect("loads");
        let refusal = check(|_| None, &moved)
            .refusal
            .expect("a moved knob refuses");
        assert!(refusal.contains("MEDULLA_ARCHIVE_RETAIN_S"), "{refusal}");
    }
}
