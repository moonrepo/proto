use compact_str::CompactString;
use version_spec::{
    Clause, Op, Range, Requirement, UnresolvedVersionSpec, Version, VersionKind, VersionSpec,
};

fn req(input: &str) -> Requirement {
    Requirement::parse(input).unwrap()
}

mod unresolved_spec {
    use super::*;

    #[test]
    fn canary() {
        for input in ["canary", " canary ", "\tcanary\n"] {
            assert_eq!(
                UnresolvedVersionSpec::parse(input).unwrap(),
                UnresolvedVersionSpec::Canary,
                "for {input:?}"
            );
        }
    }

    #[test]
    fn aliases() {
        assert_eq!(
            UnresolvedVersionSpec::parse("latest").unwrap(),
            UnresolvedVersionSpec::Alias(CompactString::new("latest"))
        );
        assert_eq!(
            UnresolvedVersionSpec::parse("stable").unwrap(),
            UnresolvedVersionSpec::Alias(CompactString::new("stable"))
        );
        // A dashed alias remains an alias when the tail is not version-like
        assert_eq!(
            UnresolvedVersionSpec::parse("lts-hydrogen").unwrap(),
            UnresolvedVersionSpec::Alias(CompactString::new("lts-hydrogen"))
        );
        assert_eq!(
            UnresolvedVersionSpec::parse("future/202x").unwrap(),
            UnresolvedVersionSpec::Alias(CompactString::new("future/202x"))
        );
    }

    #[test]
    fn versions() {
        assert_eq!(
            UnresolvedVersionSpec::parse("v1.2.3").unwrap(),
            UnresolvedVersionSpec::Version(Version::semantic(1, 2, 3))
        );
        assert_eq!(
            UnresolvedVersionSpec::parse("1.2.3").unwrap(),
            UnresolvedVersionSpec::Version(Version::semantic(1, 2, 3))
        );

        // with a revision
        assert_eq!(
            UnresolvedVersionSpec::parse("18.0.2.1").unwrap(),
            UnresolvedVersionSpec::Version(Version {
                revision: Some(1),
                ..Version::semantic(18, 0, 2)
            })
        );
        assert!(matches!(
            UnresolvedVersionSpec::parse("18.0.2.*").unwrap(),
            UnresolvedVersionSpec::Requirement(_)
        ));

        // calver, in which a year-month is fully-qualified
        assert_eq!(
            UnresolvedVersionSpec::parse("2024-02").unwrap(),
            UnresolvedVersionSpec::Version(Version {
                kind: VersionKind::Calendar,
                major: 2024,
                minor: 2,
                ..Default::default()
            })
        );
        assert_eq!(
            UnresolvedVersionSpec::parse("2024-2-26").unwrap(),
            UnresolvedVersionSpec::Version(Version::calendar(2024, 2, 26))
        );
    }

    #[test]
    fn scoped_versions() {
        assert_eq!(
            UnresolvedVersionSpec::parse("node-1.2.3").unwrap(),
            UnresolvedVersionSpec::Version(Version {
                scope: Some("node".into()),
                ..Version::semantic(1, 2, 3)
            })
        );
        assert_eq!(
            UnresolvedVersionSpec::parse("node-1.2.3-alpha.1").unwrap(),
            UnresolvedVersionSpec::Version(Version {
                scope: Some("node".into()),
                prerelease: Some("alpha.1".into()),
                ..Version::semantic(1, 2, 3)
            })
        );

        // calver
        assert_eq!(
            UnresolvedVersionSpec::parse("node-2024-02").unwrap(),
            UnresolvedVersionSpec::Version(Version {
                kind: VersionKind::Calendar,
                scope: Some("node".into()),
                major: 2024,
                minor: 2,
                ..Default::default()
            })
        );

        // A scoped partial is a requirement, not a version
        assert_eq!(
            UnresolvedVersionSpec::parse("temurin-21").unwrap(),
            UnresolvedVersionSpec::Requirement(Requirement {
                scope: Some("temurin".into()),
                major: Some(21),
                ..Default::default()
            })
        );
    }

    #[test]
    fn serde_roundtrip() {
        for value in [
            "canary",
            "latest",
            "lts-2014",
            "^1.2",
            "18.0.2.1",
            "1.2.3.0",
            "~18.0.2.1",
            "!=1.2",
            ">=1, !=1.2.3",
            "1.2.3",
            "node-1.2.3",
            "2024-2-26",
            "node-2024-02",
        ] {
            let spec = UnresolvedVersionSpec::parse(value).unwrap();
            let json = serde_json::to_string(&spec).unwrap();

            assert_eq!(
                serde_json::from_str::<UnresolvedVersionSpec>(&json).unwrap(),
                spec
            );
        }
    }

    #[test]
    fn requirements() {
        assert_eq!(
            UnresolvedVersionSpec::parse("1.2").unwrap(),
            UnresolvedVersionSpec::Requirement(Requirement {
                major: Some(1),
                minor: Some(2),
                ..Default::default()
            })
        );
        assert_eq!(
            UnresolvedVersionSpec::parse("~2000-2").unwrap(),
            UnresolvedVersionSpec::Requirement(Requirement {
                kind: VersionKind::Calendar,
                op: Op::Tilde,
                major: Some(2000),
                minor: Some(2),
                ..Default::default()
            })
        );
        assert_eq!(
            UnresolvedVersionSpec::parse("1").unwrap(),
            UnresolvedVersionSpec::Requirement(Requirement {
                major: Some(1),
                ..Default::default()
            })
        );

        // a year alone is not calver-like, so parses as semantic
        assert_eq!(
            UnresolvedVersionSpec::parse("2000").unwrap(),
            UnresolvedVersionSpec::Requirement(Requirement {
                major: Some(2000),
                ..Default::default()
            })
        );

        assert_eq!(
            UnresolvedVersionSpec::parse(">1").unwrap(),
            UnresolvedVersionSpec::Requirement(Requirement {
                op: Op::Greater,
                major: Some(1),
                ..Default::default()
            })
        );
        assert_eq!(
            UnresolvedVersionSpec::parse(">2000-10").unwrap(),
            UnresolvedVersionSpec::Requirement(Requirement {
                kind: VersionKind::Calendar,
                op: Op::Greater,
                major: Some(2000),
                minor: Some(10),
                ..Default::default()
            })
        );
        assert_eq!(
            UnresolvedVersionSpec::parse("<=1").unwrap(),
            UnresolvedVersionSpec::Requirement(Requirement {
                op: Op::LessEq,
                major: Some(1),
                ..Default::default()
            })
        );
        assert_eq!(
            UnresolvedVersionSpec::parse("<=2000-12-12").unwrap(),
            UnresolvedVersionSpec::Requirement(Requirement {
                kind: VersionKind::Calendar,
                op: Op::LessEq,
                major: Some(2000),
                minor: Some(12),
                patch: Some(12),
                ..Default::default()
            })
        );
    }

    #[test]
    fn wildcard_requirements() {
        for (input, major, minor) in [
            ("1.2.*", Some(1), Some(2)),
            ("1.2.X", Some(1), Some(2)),
            ("1.*", Some(1), None),
            ("1.x", Some(1), None),
            ("1.x.x", Some(1), None),
        ] {
            assert_eq!(
                UnresolvedVersionSpec::parse(input).unwrap(),
                UnresolvedVersionSpec::Requirement(Requirement {
                    op: Op::Wildcard,
                    major,
                    minor,
                    ..Default::default()
                }),
                "input: {input}"
            );
        }

        // dashed date-like parts parse as calendar
        assert_eq!(
            UnresolvedVersionSpec::parse("2000-02-*").unwrap(),
            UnresolvedVersionSpec::Requirement(Requirement {
                kind: VersionKind::Calendar,
                op: Op::Wildcard,
                major: Some(2000),
                minor: Some(2),
                ..Default::default()
            })
        );
    }

    #[test]
    fn requirement_lists() {
        // comma and space separated lists become a range clause
        for input in ["1, 2", "1,2", "1 2"] {
            assert_eq!(
                UnresolvedVersionSpec::parse(input).unwrap(),
                UnresolvedVersionSpec::Range(Range {
                    clauses: vec![Clause::All(vec![req("1"), req("2")])]
                }),
                "input: {input}"
            );
        }

        assert_eq!(
            UnresolvedVersionSpec::parse("2000-05, 3000-01").unwrap(),
            UnresolvedVersionSpec::Range(Range {
                clauses: vec![Clause::All(vec![req("2000-05"), req("3000-01")])]
            })
        );
    }

    #[test]
    fn any_requirements() {
        assert_eq!(
            UnresolvedVersionSpec::parse("^1.2 || ~1 || 3,4").unwrap(),
            UnresolvedVersionSpec::Range(Range {
                clauses: vec![
                    Clause::Only(req("^1.2")),
                    Clause::Only(req("~1")),
                    Clause::All(vec![req("3"), req("4")]),
                ]
            })
        );

        assert_eq!(
            UnresolvedVersionSpec::parse("^2000-10 || ~1000 || 3000-05-12,4000-09-09").unwrap(),
            UnresolvedVersionSpec::Range(Range {
                clauses: vec![
                    Clause::Only(req("^2000-10")),
                    // Inherits the calendar kind from the range
                    Clause::Only(Requirement {
                        kind: VersionKind::Calendar,
                        op: Op::Tilde,
                        major: Some(1000),
                        ..Default::default()
                    }),
                    Clause::All(vec![req("3000-05-12"), req("4000-09-09")]),
                ]
            })
        );
    }

    #[test]
    fn parses_alias() {
        assert_eq!(
            UnresolvedVersionSpec::parse("stable").unwrap(),
            UnresolvedVersionSpec::Alias(CompactString::new("stable"))
        );
        assert_eq!(
            UnresolvedVersionSpec::parse("latest").unwrap(),
            UnresolvedVersionSpec::Alias(CompactString::new("latest"))
        );
        assert_eq!(
            UnresolvedVersionSpec::parse("lts-hydrogen").unwrap(),
            UnresolvedVersionSpec::Alias(CompactString::new("lts-hydrogen"))
        );
    }

    #[test]
    fn parses_req() {
        for input in ["=1.2.3", "^1.2", "~1", ">1.2.0", "<1", "*"] {
            assert_eq!(
                UnresolvedVersionSpec::parse(input).unwrap(),
                UnresolvedVersionSpec::Requirement(req(input)),
                "input: {input}"
            );
        }

        // multiple values become a range clause
        assert_eq!(
            UnresolvedVersionSpec::parse(">1, <=1.5").unwrap(),
            UnresolvedVersionSpec::Range(Range {
                clauses: vec![Clause::All(vec![req(">1"), req("<=1.5")])]
            })
        );
    }

    #[test]
    fn parses_req_spaces() {
        // A space after the operator is still a single requirement
        assert_eq!(
            UnresolvedVersionSpec::parse("> 10").unwrap(),
            UnresolvedVersionSpec::Requirement(req(">10"))
        );
        assert_eq!(
            UnresolvedVersionSpec::parse("1.2 , 2").unwrap(),
            UnresolvedVersionSpec::Range(Range {
                clauses: vec![Clause::All(vec![req("1.2"), req("2")])]
            })
        );
        assert_eq!(
            UnresolvedVersionSpec::parse(">= 1.2 < 2").unwrap(),
            UnresolvedVersionSpec::Range(Range {
                clauses: vec![Clause::All(vec![req(">=1.2"), req("<2")])]
            })
        );
    }

    #[test]
    fn parses_req_any() {
        // clause order is preserved
        assert_eq!(
            UnresolvedVersionSpec::parse("^1 || ~2 || =3").unwrap(),
            UnresolvedVersionSpec::Range(Range {
                clauses: vec![
                    Clause::Only(req("^1")),
                    Clause::Only(req("~2")),
                    Clause::Only(req("=3")),
                ]
            })
        );
    }

    #[test]
    fn parses_version() {
        for input in ["1.2.3", "4.5.6", "7.8.9-alpha", "10.20.30+build"] {
            assert_eq!(
                UnresolvedVersionSpec::parse(input).unwrap(),
                UnresolvedVersionSpec::Version(Version::parse(input).unwrap()),
                "input: {input}"
            );
        }

        // a dotted date-like version parses as semver, not calendar
        assert_eq!(
            UnresolvedVersionSpec::parse("10.11.12").unwrap(),
            UnresolvedVersionSpec::Version(Version::semantic(10, 11, 12))
        );
    }

    #[test]
    fn parses_version_with_v() {
        assert_eq!(
            UnresolvedVersionSpec::parse("v1.2.3").unwrap(),
            UnresolvedVersionSpec::Version(Version::semantic(1, 2, 3))
        );
    }

    #[test]
    fn no_patch_becomes_req() {
        assert_eq!(
            UnresolvedVersionSpec::parse("1.2").unwrap(),
            UnresolvedVersionSpec::Requirement(Requirement {
                major: Some(1),
                minor: Some(2),
                ..Default::default()
            })
        );
    }

    #[test]
    fn no_minor_becomes_req() {
        assert_eq!(
            UnresolvedVersionSpec::parse("1").unwrap(),
            UnresolvedVersionSpec::Requirement(Requirement {
                major: Some(1),
                ..Default::default()
            })
        );
    }

    #[test]
    fn to_partial_string() {
        for (input, expected) in [
            // special variants
            ("canary", "canary"),
            ("latest", "latest"),
            ("stable", "stable"),
            ("lts-hydrogen", "lts-hydrogen"),
            // requirements, in which the operator is omitted
            ("1", "1"),
            ("~1.2", "1.2"),
            ("^1.2.3", "1.2.3"),
            (">=1.2.3-alpha", "1.2.3-alpha"),
            // requirements, in which wildcard parts are omitted
            ("1.*", "1"),
            ("1.2.*", "1.2"),
            ("1.2.3.*", "1.2.3"),
            // revisions
            ("18.0.2.1", "18.0.2.1"),
            ("~18.0.2.1", "18.0.2.1"),
            // requirements that match any version
            ("*", "latest"),
            // requirements that exclude a version
            ("!=1.2", "latest"),
            ("!=node-1.2.3", "latest"),
            // ranges
            ("^1.2 || ~1", "latest"),
            (">1, <2", "latest"),
            // versions
            ("1.2.3-rc.0", "1.2.3-rc.0"),
            ("1.2.3+build", "1.2.3"),
            // scopes are kept for both versions and requirements
            ("node-1.2.3", "node-1.2.3"),
            ("temurin-21", "temurin-21"),
            ("=temurin-21.0.2", "temurin-21.0.2"),
            // calver
            ("~2024-02", "2024-02"),
            ("node-2024-02", "node-2024-02"),
        ] {
            assert_eq!(
                UnresolvedVersionSpec::parse(input)
                    .unwrap()
                    .to_partial_string(),
                expected,
                "input: {input}"
            );
        }
    }

    #[test]
    fn get_scope() {
        for (input, expected) in [
            // versions
            ("node-1.2.3", Some("node")),
            ("node-2024-02", Some("node")),
            ("1.2.3", None),
            // requirements
            ("temurin-21", Some("temurin")),
            ("^temurin-21.0.2", Some("temurin")),
            ("^1.2", None),
            // ranges
            ("temurin-17 || temurin-21", Some("temurin")),
            (">=temurin-17 <temurin-21", Some("temurin")),
            ("temurin-17 || ^21", Some("temurin")),
            ("temurin-17 || zulu-21", None),
            ("^1 || ^2", None),
            // other variants have no scope
            ("canary", None),
            ("latest", None),
        ] {
            assert_eq!(
                UnresolvedVersionSpec::parse(input).unwrap().get_scope(),
                expected,
                "input: {input}"
            );
        }
    }

    #[test]
    fn set_scope() {
        // versions
        let mut spec = UnresolvedVersionSpec::parse("1.2.3").unwrap();
        spec.set_scope("node");

        assert_eq!(spec.get_scope(), Some("node"));
        assert_eq!(spec.to_string(), "node-1.2.3");

        // requirements
        let mut spec = UnresolvedVersionSpec::parse("^21").unwrap();
        spec.set_scope("temurin");

        assert_eq!(spec.get_scope(), Some("temurin"));
        assert_eq!(spec.to_string(), "^temurin-21");
        assert_eq!(spec.to_partial_string(), "temurin-21");

        // overwrites an existing scope
        let mut spec = UnresolvedVersionSpec::parse("node-1.2.3").unwrap();
        spec.set_scope("bun");

        assert_eq!(spec.get_scope(), Some("bun"));
        assert_eq!(spec.to_string(), "bun-1.2.3");

        // ranges
        let mut spec = UnresolvedVersionSpec::parse("^1 || ^2").unwrap();
        spec.set_scope("temurin");

        assert_eq!(spec.get_scope(), Some("temurin"));
        assert_eq!(spec.to_string(), "^temurin-1 || ^temurin-2");

        // other variants are unchanged
        for input in ["canary", "latest"] {
            let mut spec = UnresolvedVersionSpec::parse(input).unwrap();
            spec.set_scope("node");

            assert_eq!(
                spec,
                UnresolvedVersionSpec::parse(input).unwrap(),
                "input: {input}"
            );
            assert_eq!(spec.get_scope(), None, "input: {input}");
        }
    }

    mod ordering {
        use super::*;
        use std::cmp::Ordering;

        fn spec(input: &str) -> UnresolvedVersionSpec {
            UnresolvedVersionSpec::parse(input).unwrap()
        }

        fn sort_inputs<const N: usize>(inputs: [&'static str; N]) -> Vec<&'static str> {
            let mut items = inputs.map(|input| (spec(input), input));
            items.sort_by(|lhs, rhs| lhs.0.cmp(&rhs.0));
            items.iter().map(|item| item.1).collect()
        }

        #[test]
        fn orders_variants() {
            // Canary, then aliases, then everything else
            assert_eq!(
                sort_inputs(["latest", "^1", "canary", "1.2.3", "beta", "^1 || ^3"]),
                ["canary", "beta", "latest", "^1", "^1 || ^3", "1.2.3"]
            );
        }

        #[test]
        fn orders_versions_requirements_and_ranges_together() {
            assert_eq!(
                sort_inputs(["^1.2.0 || ^2", ">=1.2.0", "1.2.0", "~1.2"]),
                ["~1.2", "1.2.0", "^1.2.0 || ^2", ">=1.2.0"]
            );

            // By number, not by string
            assert_eq!(
                sort_inputs(["1.10.0", "~1.9", "2", "1.9.5"]),
                ["~1.9", "1.9.5", "1.10.0", "2"]
            );

            // Ranges, then requirements, then versions, when otherwise equal
            let range = UnresolvedVersionSpec::Range(Range {
                clauses: vec![Clause::Only(req("=1.2.3"))],
            });

            assert!(range < spec("=1.2.3"));
            assert!(spec("=1.2.3") < spec("1.2.3"));
        }

        #[test]
        fn orders_like_resolved_specs() {
            let inputs = [
                "2.0.0",
                "canary",
                "latest",
                "1.0.0-alpha",
                "beta",
                "2024-02",
                "1.0.0",
            ];

            let mut unresolved = inputs.map(spec);
            unresolved.sort();

            let mut resolved = inputs.map(|input| VersionSpec::parse(input).unwrap());
            resolved.sort();

            assert_eq!(
                unresolved.map(|spec| spec.to_string()),
                resolved.map(|spec| spec.to_string())
            );
        }

        #[test]
        fn orders_consistently() {
            let mut specs = [
                "canary",
                "latest",
                "beta",
                "*",
                "1",
                "~1",
                "=1",
                "^1 || ^3",
                "^3 || ^1",
                "1.2.3",
                "1.2.3+build",
                "=1.2.3",
                ">=1.2.3 <2",
                "1.2.3 - 2.0.0",
                "2024-02",
                "2024.2.0",
                "2024.2.0-alpha",
                "~2024-02",
                "=2024-02",
                "node-1.2.3",
                "^node-1",
            ]
            .map(spec)
            .to_vec();

            // Including shapes that are not parsed
            specs.push(UnresolvedVersionSpec::Alias(CompactString::new("canary")));
            specs.push(UnresolvedVersionSpec::Range(Range::default()));
            specs.push(UnresolvedVersionSpec::Range(Range {
                clauses: vec![Clause::Only(req("=1.2.3"))],
            }));

            // Ordering must be total, and agree with equality
            for a in &specs {
                for b in &specs {
                    assert_eq!(a.cmp(b) == Ordering::Equal, a == b, "{a:?} and {b:?}");
                    assert_eq!(a.cmp(b), b.cmp(a).reverse(), "{a:?} and {b:?}");

                    for c in &specs {
                        if a <= b && b <= c {
                            assert!(a <= c, "{a:?}, {b:?}, and {c:?}");
                        }
                    }
                }
            }
        }
    }
}
