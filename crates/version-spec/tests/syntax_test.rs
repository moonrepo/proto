use version_spec::{
    Clause, MatchesRange, MatchesRequirement, MatchesVersion, Op, Range, Requirement, Version,
    VersionKind, parse_calver, parse_calver_range, parse_calver_req, parse_semver,
    parse_semver_range, parse_semver_req,
};

mod syntax {
    use super::*;

    mod semver {
        use super::*;

        #[test]
        fn parses() {
            assert_eq!(
                parse_semver("0.0.0").unwrap(),
                Version {
                    major: 0,
                    minor: 0,
                    patch: 0,
                    ..Default::default()
                }
            );

            assert_eq!(
                parse_semver("1.2.3").unwrap(),
                Version {
                    major: 1,
                    minor: 2,
                    patch: 3,
                    ..Default::default()
                }
            );

            assert_eq!(
                parse_semver("10.20.30").unwrap(),
                Version {
                    major: 10,
                    minor: 20,
                    patch: 30,
                    ..Default::default()
                }
            );

            assert_eq!(
                parse_semver("123.456.789").unwrap(),
                Version {
                    major: 123,
                    minor: 456,
                    patch: 789,
                    ..Default::default()
                }
            );
        }

        #[test]
        fn parses_and_trims_whitespace() {
            assert_eq!(
                parse_semver("  1.2.3  ").unwrap(),
                Version {
                    major: 1,
                    minor: 2,
                    patch: 3,
                    ..Default::default()
                }
            );
        }

        #[test]
        fn parses_max_u32() {
            assert_eq!(parse_semver("4294967295.0.0").unwrap().major, u32::MAX);
        }

        #[test]
        fn parses_pre() {
            for (input, pre) in [
                ("1.2.3-0", "0"),
                ("1.2.3-alpha", "alpha"),
                ("1.2.3-alpha.1", "alpha.1"),
                ("1.2.3-rc.1.2", "rc.1.2"),
                ("1.2.3-beta-2", "beta-2"),
                ("1.2.3-un_stable", "un_stable"),
                // A pre-release identifier may start with a hyphen; semver
                // allows "[0-9A-Za-z-]+", including a leading "-" (issue #1093)
                ("1.2.3--canary", "-canary"),
                ("1.2.3--canary.9.0c3f3b7.0", "-canary.9.0c3f3b7.0"),
            ] {
                assert_eq!(
                    parse_semver(input).unwrap(),
                    Version {
                        major: 1,
                        minor: 2,
                        patch: 3,
                        prerelease: Some(pre.into()),
                        ..Default::default()
                    },
                    "input: {input}"
                );
            }
        }

        #[test]
        fn parses_pre_with_leading_hyphen() {
            // https://github.com/moonrepo/proto/issues/1093
            // "1.0.6--canary.9.0c3f3b7.0" is published on npm as
            // @storybook/react-docgen-typescript-plugin, and reaches
            // ordinary yarn.lock files transitively.
            let version = parse_semver("1.0.6--canary.9.0c3f3b7.0").unwrap();

            assert_eq!(
                version,
                Version {
                    major: 1,
                    minor: 0,
                    patch: 6,
                    prerelease: Some("-canary.9.0c3f3b7.0".into()),
                    ..Default::default()
                }
            );

            // The leading hyphen round-trips back to the original string
            assert_eq!(version.to_string(), "1.0.6--canary.9.0c3f3b7.0");

            // The same pre-release is still recognized behind a scope, so the
            // scope lookahead is not confused by the doubled hyphen
            assert_eq!(
                parse_semver("foo-1.0.6--canary.9.0c3f3b7.0").unwrap(),
                Version {
                    scope: Some("foo".into()),
                    major: 1,
                    minor: 0,
                    patch: 6,
                    prerelease: Some("-canary.9.0c3f3b7.0".into()),
                    ..Default::default()
                }
            );
        }

        #[test]
        fn parses_build() {
            for (input, build) in [
                ("1.2.3+build", "build"),
                ("1.2.3+build.123", "build.123"),
                ("1.2.3+exp.sha.5114f85", "exp.sha.5114f85"),
                // A build identifier may also start with a hyphen (issue #1093)
                ("1.2.3+-build", "-build"),
            ] {
                assert_eq!(
                    parse_semver(input).unwrap(),
                    Version {
                        major: 1,
                        minor: 2,
                        patch: 3,
                        build: Some(build.into()),
                        ..Default::default()
                    },
                    "input: {input}"
                );
            }
        }

        #[test]
        fn parses_pre_and_build() {
            assert_eq!(
                parse_semver("1.2.3-beta.1+exp.sha.5114f85").unwrap(),
                Version {
                    major: 1,
                    minor: 2,
                    patch: 3,
                    prerelease: Some("beta.1".into()),
                    build: Some("exp.sha.5114f85".into()),
                    ..Default::default()
                }
            );
        }

        #[test]
        fn parses_scope() {
            for (input, scope) in [
                ("node-1.2.3", "node"),
                ("foo-bar-1.2.3", "foo-bar"),
                ("foo_bar-1.2.3", "foo_bar"),
                ("a1-1.2.3", "a1"),
                ("v8-1.2.3", "v8"),
                ("node-16-1.2.3", "node-16"),
            ] {
                assert_eq!(
                    parse_semver(input).unwrap(),
                    Version {
                        scope: Some(scope.into()),
                        major: 1,
                        minor: 2,
                        patch: 3,
                        ..Default::default()
                    },
                    "input: {input}"
                );
            }

            // multi-digit version parts
            assert_eq!(
                parse_semver("graalvm-ce-21.0.2").unwrap(),
                Version {
                    scope: Some("graalvm-ce".into()),
                    major: 21,
                    minor: 0,
                    patch: 2,
                    ..Default::default()
                }
            );
        }

        #[test]
        fn parses_scope_with_trailing_dash() {
            assert_eq!(
                parse_semver("foo--1.2.3").unwrap(),
                Version {
                    scope: Some("foo-".into()),
                    major: 1,
                    minor: 2,
                    patch: 3,
                    ..Default::default()
                }
            );
        }

        #[test]
        fn parses_scope_with_pre_and_build() {
            assert_eq!(
                parse_semver("node-1.2.3-alpha.1+build.5").unwrap(),
                Version {
                    scope: Some("node".into()),
                    major: 1,
                    minor: 2,
                    patch: 3,
                    prerelease: Some("alpha.1".into()),
                    build: Some("build.5".into()),
                    ..Default::default()
                }
            );
        }

        #[test]
        fn prefers_pre_over_scope() {
            // A pre-release is not extracted as a scope
            assert_eq!(
                parse_semver("1.2.3-alpha").unwrap(),
                Version {
                    major: 1,
                    minor: 2,
                    patch: 3,
                    prerelease: Some("alpha".into()),
                    ..Default::default()
                }
            );

            // Even when the pre-release looks like a version
            assert_eq!(
                parse_semver("1.2.3-4.5.6").unwrap(),
                Version {
                    major: 1,
                    minor: 2,
                    patch: 3,
                    prerelease: Some("4.5.6".into()),
                    ..Default::default()
                }
            );
        }

        #[test]
        fn errors_incomplete() {
            assert!(parse_semver("").is_err());
            assert!(parse_semver("1").is_err());
            assert!(parse_semver("1.2").is_err());
            assert!(parse_semver("1.2.").is_err());
        }

        #[test]
        fn errors_too_many_parts() {
            assert!(parse_semver("1.2.3.4.5").is_err());
        }

        #[test]
        fn parses_revision() {
            assert_eq!(
                parse_semver("18.0.2.1").unwrap(),
                Version {
                    revision: Some(1),
                    ..Version::new(18, 0, 2)
                }
            );

            // An explicit 0 is kept
            assert_eq!(
                parse_semver("1.2.3.0").unwrap(),
                Version {
                    revision: Some(0),
                    ..Version::new(1, 2, 3)
                }
            );

            assert_eq!(
                parse_semver("v1.2.3.4-rc.1+build.5").unwrap(),
                Version {
                    revision: Some(4),
                    prerelease: Some("rc.1".into()),
                    build: Some("build.5".into()),
                    ..Version::new(1, 2, 3)
                }
            );

            assert_eq!(
                parse_semver("temurin-18.0.2.1").unwrap(),
                Version {
                    scope: Some("temurin".into()),
                    revision: Some(1),
                    ..Version::new(18, 0, 2)
                }
            );
        }

        #[test]
        fn errors_invalid_revision() {
            assert!(parse_semver("1.2.3.").is_err());
            assert!(parse_semver("1.2.3.04").is_err());
            assert!(parse_semver("1.2.3.x").is_err());
            assert!(parse_semver("1.2.3.4294967296").is_err());
        }

        #[test]
        fn errors_leading_zeros() {
            assert!(parse_semver("01.2.3").is_err());
            assert!(parse_semver("1.02.3").is_err());
            assert!(parse_semver("1.2.03").is_err());
        }

        #[test]
        fn errors_invalid_separators() {
            assert!(parse_semver("1-2-3").is_err());
            assert!(parse_semver("1x2x3").is_err());
            assert!(parse_semver("1.2-3").is_err());
        }

        #[test]
        fn errors_aliases() {
            assert!(parse_semver("latest").is_err());
            assert!(parse_semver("node").is_err());
        }

        #[test]
        fn errors_scoped_partials() {
            assert!(parse_semver("node-1").is_err());
            assert!(parse_semver("node-1.2").is_err());
        }

        #[test]
        fn parses_v_prefix() {
            // A leading "v" or "V" is ignored
            for input in ["v1.2.3", "V1.2.3"] {
                assert_eq!(
                    parse_semver(input).unwrap(),
                    Version {
                        major: 1,
                        minor: 2,
                        patch: 3,
                        ..Default::default()
                    },
                    "input: {input}"
                );
            }
        }

        #[test]
        fn errors_dangling_anchors() {
            assert!(parse_semver("1.2.3-").is_err());
            assert!(parse_semver("1.2.3+").is_err());
            assert!(parse_semver("-1.2.3").is_err());
            assert!(parse_semver("+1.2.3").is_err());
        }

        #[test]
        fn errors_trailing_input() {
            assert!(parse_semver("1.2.3abc").is_err());
            assert!(parse_semver("1.2.30 alpha").is_err());
            assert!(parse_semver("1.2.3, 4.5.6").is_err());
            assert!(parse_semver(">=1.2.3").is_err());
        }

        #[test]
        fn errors_number_overflow() {
            // u32::MAX + 1
            let error = parse_semver("4294967296.0.0").unwrap_err();

            assert!(error.to_string().contains("failed to parse major version"));
        }
    }

    mod semver_req {
        use super::*;

        #[test]
        fn parses_wildcard() {
            for input in ["", "*", "  *  ", "x", "X"] {
                assert_eq!(
                    parse_semver_req(input).unwrap(),
                    Requirement {
                        op: Op::Wildcard,
                        ..Default::default()
                    },
                    "input: {input:?}"
                );
            }
        }

        #[test]
        fn parses_partial() {
            // No operator defaults to a tilde match
            assert_eq!(
                parse_semver_req("1").unwrap(),
                Requirement {
                    major: Some(1),
                    ..Default::default()
                }
            );

            assert_eq!(
                parse_semver_req("0").unwrap(),
                Requirement {
                    major: Some(0),
                    ..Default::default()
                }
            );

            assert_eq!(
                parse_semver_req("1.2").unwrap(),
                Requirement {
                    major: Some(1),
                    minor: Some(2),
                    ..Default::default()
                }
            );
        }

        #[test]
        fn parses_full() {
            assert_eq!(
                parse_semver_req("1.2.3").unwrap(),
                Requirement {
                    major: Some(1),
                    minor: Some(2),
                    patch: Some(3),
                    ..Default::default()
                }
            );

            assert_eq!(
                parse_semver_req("10.20.30").unwrap(),
                Requirement {
                    major: Some(10),
                    minor: Some(20),
                    patch: Some(30),
                    ..Default::default()
                }
            );
        }

        #[test]
        fn parses_part_wildcards() {
            // A wildcard part matches any value, and marks the
            // whole requirement as a wildcard match
            for (input, major, minor) in [
                ("1.*", Some(1), None),
                ("1.x", Some(1), None),
                ("1.X", Some(1), None),
                ("1.2.*", Some(1), Some(2)),
                ("1.2.x", Some(1), Some(2)),
                ("1.2.X", Some(1), Some(2)),
            ] {
                assert_eq!(
                    parse_semver_req(input).unwrap(),
                    Requirement {
                        op: Op::Wildcard,
                        major,
                        minor,
                        ..Default::default()
                    },
                    "input: {input}"
                );
            }
        }

        #[test]
        fn parses_ops() {
            for (input, op) in [
                ("=1.2.3", Op::Exact),
                ("==1.2.3", Op::Exact),
                ("!=1.2.3", Op::NotEqual),
                (">1.2.3", Op::Greater),
                (">=1.2.3", Op::GreaterEq),
                ("<1.2.3", Op::Less),
                ("<=1.2.3", Op::LessEq),
                ("~1.2.3", Op::Tilde),
                ("^1.2.3", Op::Caret),
            ] {
                assert_eq!(
                    parse_semver_req(input).unwrap(),
                    Requirement {
                        op,
                        major: Some(1),
                        minor: Some(2),
                        patch: Some(3),
                        ..Default::default()
                    },
                    "input: {input}"
                );
            }
        }

        #[test]
        fn parses_ops_with_partial() {
            assert_eq!(
                parse_semver_req(">=1").unwrap(),
                Requirement {
                    op: Op::GreaterEq,
                    major: Some(1),
                    ..Default::default()
                }
            );

            assert_eq!(
                parse_semver_req("~1.2").unwrap(),
                Requirement {
                    op: Op::Tilde,
                    major: Some(1),
                    minor: Some(2),
                    ..Default::default()
                }
            );

            assert_eq!(
                parse_semver_req("^0.5").unwrap(),
                Requirement {
                    op: Op::Caret,
                    major: Some(0),
                    minor: Some(5),
                    ..Default::default()
                }
            );

            // with a wildcard part
            assert_eq!(
                parse_semver_req(">=1.x").unwrap(),
                Requirement {
                    op: Op::GreaterEq,
                    major: Some(1),
                    ..Default::default()
                }
            );
        }

        #[test]
        fn parses_not_equal_with_partial() {
            assert_eq!(
                parse_semver_req("!=1.2").unwrap(),
                Requirement {
                    op: Op::NotEqual,
                    major: Some(1),
                    minor: Some(2),
                    ..Default::default()
                }
            );

            // An explicit operator is kept for a wildcard part
            assert_eq!(
                parse_semver_req("!=1.2.*").unwrap(),
                Requirement {
                    op: Op::NotEqual,
                    major: Some(1),
                    minor: Some(2),
                    ..Default::default()
                }
            );

            assert_eq!(
                parse_semver_req("!=node-1.2.3-rc.1").unwrap(),
                Requirement {
                    op: Op::NotEqual,
                    scope: Some("node".into()),
                    major: Some(1),
                    minor: Some(2),
                    patch: Some(3),
                    prerelease: Some("rc.1".into()),
                    ..Default::default()
                }
            );
        }

        #[test]
        fn parses_op_with_whitespace() {
            for (input, op) in [
                ("= 1.2.3", Op::Exact),
                ("!= 1.2.3", Op::NotEqual),
                ("> 1.2.3", Op::Greater),
                (">= 1.2.3", Op::GreaterEq),
                ("<  1.2.3", Op::Less),
                ("<=  1.2.3", Op::LessEq),
                ("~ 1.2.3", Op::Tilde),
                ("^ 1.2.3", Op::Caret),
            ] {
                assert_eq!(
                    parse_semver_req(input).unwrap(),
                    Requirement {
                        op,
                        major: Some(1),
                        minor: Some(2),
                        patch: Some(3),
                        ..Default::default()
                    },
                    "input: {input}"
                );
            }
        }

        #[test]
        fn parses_pre() {
            assert_eq!(
                parse_semver_req("1.2.3-alpha").unwrap(),
                Requirement {
                    major: Some(1),
                    minor: Some(2),
                    patch: Some(3),
                    prerelease: Some("alpha".into()),
                    ..Default::default()
                }
            );

            assert_eq!(
                parse_semver_req("<2.4.0-0").unwrap(),
                Requirement {
                    op: Op::Less,
                    major: Some(2),
                    minor: Some(4),
                    patch: Some(0),
                    prerelease: Some("0".into()),
                    ..Default::default()
                }
            );

            assert_eq!(
                parse_semver_req("^1.2.3-beta.1").unwrap(),
                Requirement {
                    op: Op::Caret,
                    major: Some(1),
                    minor: Some(2),
                    patch: Some(3),
                    prerelease: Some("beta.1".into()),
                    ..Default::default()
                }
            );
        }

        #[test]
        fn parses_and_trims_whitespace() {
            assert_eq!(
                parse_semver_req("  >=1.2  ").unwrap(),
                Requirement {
                    op: Op::GreaterEq,
                    major: Some(1),
                    minor: Some(2),
                    ..Default::default()
                }
            );
        }

        #[test]
        fn errors_missing_version() {
            assert!(parse_semver_req(">=").is_err());
            assert!(parse_semver_req("~").is_err());
            assert!(parse_semver_req("^").is_err());
            assert!(parse_semver_req("1.").is_err());
            assert!(parse_semver_req("node-").is_err());
        }

        #[test]
        fn errors_invalid_ops() {
            assert!(parse_semver_req("=>1.2").is_err());
            assert!(parse_semver_req("=<1.2").is_err());
            assert!(parse_semver_req(">>1.2").is_err());
            assert!(parse_semver_req("=!1.2").is_err());
            assert!(parse_semver_req("!1.2").is_err());
            assert!(parse_semver_req("!==1.2").is_err());
        }

        #[test]
        fn errors_interior_whitespace() {
            // Whitespace is only allowed after the operator
            assert!(parse_semver_req("1.2 .3").is_err());
            assert!(parse_semver_req("1 .2.3").is_err());
            assert!(parse_semver_req("> =1.2").is_err());
        }

        #[test]
        fn errors_multiple_reqs() {
            // Comma/space separated requirement lists are split upstream
            assert!(parse_semver_req("1.2, 3.4").is_err());
            assert!(parse_semver_req(">=1.2.7 <1.3.0").is_err());
            assert!(parse_semver_req("1.2 || 3.4").is_err());
        }

        #[test]
        fn parses_scope() {
            for (input, scope, major, minor, patch) in [
                ("node-1.2.3", "node", Some(1), Some(2), Some(3)),
                ("node-1", "node", Some(1), None, None),
                ("gcc-12", "gcc", Some(12), None, None),
                ("foo-bar-1.2", "foo-bar", Some(1), Some(2), None),
                ("foo_bar-1.2", "foo_bar", Some(1), Some(2), None),
                ("v8-10.1", "v8", Some(10), Some(1), None),
                ("node-16-1.2", "node-16", Some(1), Some(2), None),
            ] {
                assert_eq!(
                    parse_semver_req(input).unwrap(),
                    Requirement {
                        scope: Some(scope.into()),
                        major,
                        minor,
                        patch,
                        ..Default::default()
                    },
                    "input: {input}"
                );
            }
        }

        #[test]
        fn parses_scope_with_part_wildcard() {
            assert_eq!(
                parse_semver_req("node-1.x").unwrap(),
                Requirement {
                    op: Op::Wildcard,
                    scope: Some("node".into()),
                    major: Some(1),
                    ..Default::default()
                }
            );
        }

        #[test]
        fn parses_scope_with_trailing_dash() {
            assert_eq!(
                parse_semver_req("foo--1.2").unwrap(),
                Requirement {
                    scope: Some("foo-".into()),
                    major: Some(1),
                    minor: Some(2),
                    ..Default::default()
                }
            );
        }

        #[test]
        fn parses_scope_with_op() {
            assert_eq!(
                parse_semver_req(">=node-1.2").unwrap(),
                Requirement {
                    op: Op::GreaterEq,
                    scope: Some("node".into()),
                    major: Some(1),
                    minor: Some(2),
                    ..Default::default()
                }
            );

            assert_eq!(
                parse_semver_req("~ node-16").unwrap(),
                Requirement {
                    op: Op::Tilde,
                    scope: Some("node".into()),
                    major: Some(16),
                    ..Default::default()
                }
            );
        }

        #[test]
        fn parses_scope_with_pre() {
            assert_eq!(
                parse_semver_req("node-1.2.3-alpha").unwrap(),
                Requirement {
                    scope: Some("node".into()),
                    major: Some(1),
                    minor: Some(2),
                    patch: Some(3),
                    prerelease: Some("alpha".into()),
                    ..Default::default()
                }
            );

            assert_eq!(
                parse_semver_req("node-1.2-rc.1").unwrap(),
                Requirement {
                    scope: Some("node".into()),
                    major: Some(1),
                    minor: Some(2),
                    prerelease: Some("rc.1".into()),
                    ..Default::default()
                }
            );
        }

        #[test]
        fn parses_scope_with_wildcard() {
            for input in ["node-*", "node-x", "node-X"] {
                assert_eq!(
                    parse_semver_req(input).unwrap(),
                    Requirement {
                        op: Op::Wildcard,
                        scope: Some("node".into()),
                        ..Default::default()
                    },
                    "input: {input}"
                );
            }
        }

        #[test]
        fn parses_v_prefix() {
            // A leading "v" or "V" is ignored
            assert_eq!(
                parse_semver_req("v1.2.3").unwrap(),
                parse_semver_req("1.2.3").unwrap()
            );
            assert_eq!(
                parse_semver_req(">=V1.2").unwrap(),
                parse_semver_req(">=1.2").unwrap()
            );
            assert_eq!(
                parse_semver_req("~ v1").unwrap(),
                parse_semver_req("~1").unwrap()
            );
        }

        #[test]
        fn errors_leading_zeros() {
            assert!(parse_semver_req("01").is_err());
            assert!(parse_semver_req("1.02").is_err());
            assert!(parse_semver_req("1.2.03").is_err());
        }

        #[test]
        fn errors_too_many_parts() {
            assert!(parse_semver_req("1.2.3.4.5").is_err());
        }

        #[test]
        fn parses_revision() {
            assert_eq!(
                parse_semver_req("=18.0.2.1").unwrap(),
                Requirement {
                    op: Op::Exact,
                    major: Some(18),
                    minor: Some(0),
                    patch: Some(2),
                    revision: Some(1),
                    ..Default::default()
                }
            );

            assert_eq!(
                parse_semver_req(">=node-1.2.3.4-rc.1").unwrap(),
                Requirement {
                    op: Op::GreaterEq,
                    scope: Some("node".into()),
                    major: Some(1),
                    minor: Some(2),
                    patch: Some(3),
                    revision: Some(4),
                    prerelease: Some("rc.1".into()),
                    ..Default::default()
                }
            );

            // A wildcard revision is a wildcard match
            assert_eq!(
                parse_semver_req("1.2.3.*").unwrap(),
                Requirement {
                    op: Op::Wildcard,
                    major: Some(1),
                    minor: Some(2),
                    patch: Some(3),
                    ..Default::default()
                }
            );

            // Unless an operator was defined
            assert_eq!(
                parse_semver_req("!=1.2.3.x").unwrap(),
                Requirement {
                    op: Op::NotEqual,
                    major: Some(1),
                    minor: Some(2),
                    patch: Some(3),
                    ..Default::default()
                }
            );
        }

        #[test]
        fn errors_invalid_revision() {
            assert!(parse_semver_req("1.2.3.").is_err());
            assert!(parse_semver_req("1.2.3.04").is_err());
            assert!(parse_semver_req("1.2.*.4").is_err());
            assert!(parse_semver_req("1.*.3.4").is_err());
        }

        #[test]
        fn errors_dangling_anchors() {
            assert!(parse_semver_req("1.2.3-").is_err());
            assert!(parse_semver_req("1.2.3+").is_err());
        }

        #[test]
        fn parses_and_ignores_build_metadata() {
            assert_eq!(
                parse_semver_req("1.2.3+build").unwrap(),
                parse_semver_req("1.2.3").unwrap()
            );
            assert_eq!(
                parse_semver_req(">=1.2.3-alpha+build").unwrap(),
                parse_semver_req(">=1.2.3-alpha").unwrap()
            );
            assert_eq!(
                parse_semver_req("node-1.2+build.5").unwrap(),
                parse_semver_req("node-1.2").unwrap()
            );
        }

        #[test]
        fn errors_number_overflow() {
            // u32::MAX + 1
            let error = parse_semver_req("4294967296").unwrap_err();

            assert!(error.to_string().contains("failed to parse major version"));
        }
    }

    mod semver_range {
        use super::*;

        fn req(input: &str) -> Requirement {
            parse_semver_req(input).unwrap()
        }

        fn ver(input: &str) -> Box<Version> {
            Box::new(parse_semver(input).unwrap())
        }

        #[test]
        fn parses_single() {
            assert_eq!(
                parse_semver_range("^1.2").unwrap(),
                Range {
                    clauses: vec![Clause::Only(Requirement {
                        op: Op::Caret,
                        major: Some(1),
                        minor: Some(2),
                        ..Default::default()
                    })]
                }
            );

            assert_eq!(
                parse_semver_range("1.2.3").unwrap(),
                Range {
                    clauses: vec![Clause::Only(req("1.2.3"))]
                }
            );
        }

        #[test]
        fn parses_wildcard() {
            for input in ["", "*", "  *  ", "x", "X"] {
                assert_eq!(
                    parse_semver_range(input).unwrap(),
                    Range::default(),
                    "input: {input:?}"
                );
            }
        }

        #[test]
        fn parses_and() {
            // " ", "&&", and "," are supported
            for input in [
                "^1 && <1.5",
                "^1, <1.5",
                "^1,<1.5",
                "^1&&<1.5",
                "^1  &&  <1.5",
                "^1 <1.5",
                "^1  <1.5",
                "^1   <1.5",
            ] {
                assert_eq!(
                    parse_semver_range(input).unwrap(),
                    Range {
                        clauses: vec![Clause::All(vec![req("^1"), req("<1.5")])]
                    },
                    "input: {input}"
                );
            }

            assert_eq!(
                parse_semver_range(">=1.2.7 <1.3.0").unwrap(),
                Range {
                    clauses: vec![Clause::All(vec![req(">=1.2.7"), req("<1.3.0")])]
                }
            );

            // Including exclusions
            for input in [">=1.0, !=1.2.3", ">=1.0 !=1.2.3", ">=1.0 && != 1.2.3"] {
                assert_eq!(
                    parse_semver_range(input).unwrap(),
                    Range {
                        clauses: vec![Clause::All(vec![req(">=1.0"), req("!=1.2.3")])]
                    },
                    "input: {input}"
                );
            }

            assert_eq!(
                parse_calver_range(">=2024-01, !=2024-03").unwrap(),
                Range {
                    clauses: vec![Clause::All(vec![
                        parse_calver_req(">=2024-01").unwrap(),
                        parse_calver_req("!=2024-03").unwrap()
                    ])]
                }
            );
        }

        #[test]
        fn parses_or() {
            assert_eq!(
                parse_semver_range("^1 || ^2 || ~3").unwrap(),
                Range {
                    clauses: vec![
                        Clause::Only(req("^1")),
                        Clause::Only(req("^2")),
                        Clause::Only(req("~3")),
                    ]
                }
            );

            assert_eq!(
                parse_semver_range("1||2").unwrap(),
                Range {
                    clauses: vec![Clause::Only(req("1")), Clause::Only(req("2"))]
                }
            );
        }

        #[test]
        fn parses_and_or() {
            assert_eq!(
                parse_semver_range("^1 && <1.5 || >=2, <2.5 || 3.x").unwrap(),
                Range {
                    clauses: vec![
                        Clause::All(vec![req("^1"), req("<1.5")]),
                        Clause::All(vec![req(">=2"), req("<2.5")]),
                        Clause::Only(req("3.x")),
                    ]
                }
            );
        }

        #[test]
        fn parses_full_reqs() {
            // Requirements keep their pre/scope support within ranges
            assert_eq!(
                parse_semver_range(">=1.2.3-alpha && <2.0.0 || node-16-1.2").unwrap(),
                Range {
                    clauses: vec![
                        Clause::All(vec![req(">=1.2.3-alpha"), req("<2.0.0")]),
                        Clause::Only(req("node-16-1.2")),
                    ]
                }
            );

            // Scoped requirements are not limited to the final clause
            assert_eq!(
                parse_semver_range("node-1.2 || node-*").unwrap(),
                Range {
                    clauses: vec![Clause::Only(req("node-1.2")), Clause::Only(req("node-*"))]
                }
            );
        }

        #[test]
        fn parses_and_trims_whitespace() {
            assert_eq!(
                parse_semver_range("  ^1 || ^2  ").unwrap(),
                Range {
                    clauses: vec![Clause::Only(req("^1")), Clause::Only(req("^2"))]
                }
            );
        }

        #[test]
        fn parses_between() {
            for input in ["1.2.3 - 2.3.4", "1.2.3  -  2.3.4"] {
                assert_eq!(
                    parse_semver_range(input).unwrap(),
                    Range {
                        clauses: vec![Clause::Between(ver("1.2.3"), ver("2.3.4"))]
                    },
                    "input: {input}"
                );
            }
        }

        #[test]
        fn parses_between_with_pre_and_build() {
            assert_eq!(
                parse_semver_range("1.2.3-alpha - 2.3.4-beta.1").unwrap(),
                Range {
                    clauses: vec![Clause::Between(ver("1.2.3-alpha"), ver("2.3.4-beta.1"))]
                }
            );

            assert_eq!(
                parse_semver_range("1.2.3+build - 2.3.4").unwrap(),
                Range {
                    clauses: vec![Clause::Between(ver("1.2.3+build"), ver("2.3.4"))]
                }
            );
        }

        #[test]
        fn parses_revision() {
            assert_eq!(
                parse_semver_range("18.0.2.1 - 18.0.3").unwrap(),
                Range {
                    clauses: vec![Clause::Between(ver("18.0.2.1"), ver("18.0.3"))]
                }
            );

            assert_eq!(
                parse_semver_range(">=1.2.3.4 <2 || 3.0.0.*").unwrap(),
                Range {
                    clauses: vec![
                        Clause::All(vec![req(">=1.2.3.4"), req("<2")]),
                        Clause::Only(req("3.0.0.*")),
                    ]
                }
            );
        }

        #[test]
        fn parses_between_with_or() {
            assert_eq!(
                parse_semver_range("1.2.3 - 2.3.4 || ^3").unwrap(),
                Range {
                    clauses: vec![
                        Clause::Between(ver("1.2.3"), ver("2.3.4")),
                        Clause::Only(req("^3")),
                    ]
                }
            );

            assert_eq!(
                parse_semver_range("^0.5 || 1.2.3 - 2.3.4").unwrap(),
                Range {
                    clauses: vec![
                        Clause::Only(req("^0.5")),
                        Clause::Between(ver("1.2.3"), ver("2.3.4")),
                    ]
                }
            );
        }

        #[test]
        fn parses_v_prefix() {
            // A leading "v" or "V" is ignored
            assert_eq!(
                parse_semver_range("v1 || v1.2.3 - V2.0.0").unwrap(),
                Range {
                    clauses: vec![
                        Clause::Only(req("1")),
                        Clause::Between(ver("1.2.3"), ver("2.0.0")),
                    ]
                }
            );
        }

        #[test]
        fn prefers_pre_over_between() {
            // Without whitespace, the hyphen starts a pre-release
            assert_eq!(
                parse_semver_range("1.2.3-2.3.4").unwrap(),
                Range {
                    clauses: vec![Clause::Only(req("1.2.3-2.3.4"))]
                }
            );
        }

        #[test]
        fn errors_incomplete_clauses() {
            assert!(parse_semver_range("||").is_err());
            assert!(parse_semver_range("^1 ||").is_err());
            assert!(parse_semver_range("|| ^1").is_err());
            assert!(parse_semver_range("^1 &&").is_err());
            assert!(parse_semver_range("&& ^1").is_err());
            assert!(parse_semver_range("^1 && || ^2").is_err());
        }

        #[test]
        fn parses_many_ands() {
            for input in ["^1 && <1.5 && <1.8", "^1, <1.5, <1.8", "^1 <1.5 <1.8"] {
                assert_eq!(
                    parse_semver_range(input).unwrap(),
                    Range {
                        clauses: vec![Clause::All(vec![req("^1"), req("<1.5"), req("<1.8")])]
                    },
                    "input: {input}"
                );
            }
        }

        #[test]
        fn errors_invalid_separators() {
            assert!(parse_semver_range("^1 | ^2").is_err());
            assert!(parse_semver_range("^1 or ^2").is_err());
        }

        #[test]
        fn errors_between_with_partial_versions() {
            // Both sides must be fully qualified
            assert!(parse_semver_range("1.2 - 2.3.4").is_err());
            assert!(parse_semver_range("1.2.3 - 2.3").is_err());
            assert!(parse_semver_range("1 - 2").is_err());
            assert!(parse_semver_range("1.2.3 - x").is_err());
        }

        #[test]
        fn errors_between_with_ops() {
            assert!(parse_semver_range("^1.0.0 - 2.0.0").is_err());
            assert!(parse_semver_range(">=1.2.3 - 2.3.4").is_err());
        }

        #[test]
        fn errors_between_with_and() {
            // A bounded range cannot be combined with an "and"
            assert!(parse_semver_range("^1 && 1.2.3 - 2.0.0").is_err());
            assert!(parse_semver_range("1.2.3 - 2.0.0 && <3").is_err());
        }

        #[test]
        fn errors_between_incomplete() {
            assert!(parse_semver_range("1.2.3 -").is_err());
            assert!(parse_semver_range("- 2.3.4").is_err());
            assert!(parse_semver_range("1.2.3 -2.3.4").is_err());
            assert!(parse_semver_range("1.2.3- 2.3.4").is_err());
        }

        #[test]
        fn gets_clause_scope() {
            // Only has the requirement's scope
            assert_eq!(Clause::Only(req("temurin-21")).get_scope(), Some("temurin"));
            assert_eq!(Clause::Only(req("^21")).get_scope(), None);

            // All requires every scoped requirement to agree,
            // while unscoped requirements are ignored
            assert_eq!(
                Clause::All(vec![req(">=temurin-17"), req("<temurin-21")]).get_scope(),
                Some("temurin")
            );
            assert_eq!(
                Clause::All(vec![req(">=temurin-17"), req("<zulu-21")]).get_scope(),
                None
            );
            assert_eq!(
                Clause::All(vec![req(">=17"), req("<temurin-21")]).get_scope(),
                Some("temurin")
            );
            assert_eq!(
                Clause::All(vec![req(">=temurin-17"), req("<21")]).get_scope(),
                Some("temurin")
            );
            assert_eq!(Clause::All(vec![req(">=17"), req("<21")]).get_scope(), None);
            assert_eq!(Clause::All(vec![]).get_scope(), None);

            // Between requires both versions to agree exactly
            assert_eq!(
                Clause::Between(ver("temurin-1.2.3"), ver("temurin-2.0.0")).get_scope(),
                Some("temurin")
            );
            assert_eq!(
                Clause::Between(ver("temurin-1.2.3"), ver("zulu-2.0.0")).get_scope(),
                None
            );
            assert_eq!(
                Clause::Between(ver("temurin-1.2.3"), ver("2.0.0")).get_scope(),
                None
            );
            assert_eq!(
                Clause::Between(ver("1.2.3"), ver("2.0.0")).get_scope(),
                None
            );
        }

        #[test]
        fn gets_range_scope() {
            for (input, expected) in [
                ("temurin-17 || temurin-21", Some("temurin")),
                (">=temurin-17 <temurin-21", Some("temurin")),
                // Unscoped clauses are ignored
                ("temurin-17 || ^21", Some("temurin")),
                ("temurin-1.2.3 - temurin-2.0.0", Some("temurin")),
                // A partially scoped between has no scope
                ("1.2.3 - temurin-2.0.0", None),
                ("temurin-1.2.3 - 2.0.0", None),
                // Conflicting scopes have no scope
                ("temurin-17 || zulu-21", None),
                ("^1 || ^2", None),
                ("*", None),
            ] {
                assert_eq!(
                    parse_semver_range(input).unwrap().get_scope(),
                    expected,
                    "input: {input}"
                );
            }
        }

        #[test]
        fn parses_scoped_between() {
            let scoped = |scope: &str, input: &str| {
                Box::new(Version {
                    scope: Some(scope.into()),
                    ..parse_semver(input).unwrap()
                })
            };

            for (input, lower, upper) in [
                (
                    "temurin-1.2.3 - temurin-2.0.0",
                    scoped("temurin", "1.2.3"),
                    scoped("temurin", "2.0.0"),
                ),
                (
                    "temurin-1.2.3 - 2.0.0",
                    scoped("temurin", "1.2.3"),
                    ver("2.0.0"),
                ),
                (
                    "1.2.3 - temurin-2.0.0",
                    ver("1.2.3"),
                    scoped("temurin", "2.0.0"),
                ),
                // A scope segment that looks like the start of a version
                (
                    "node-16-1.2.3 - node-16-2.0.0",
                    scoped("node-16", "1.2.3"),
                    scoped("node-16", "2.0.0"),
                ),
                (
                    "node-1.2.3-alpha - node-2.0.0+build",
                    scoped("node", "1.2.3-alpha"),
                    scoped("node", "2.0.0+build"),
                ),
            ] {
                assert_eq!(
                    parse_semver_range(input).unwrap(),
                    Range {
                        clauses: vec![Clause::Between(lower, upper)]
                    },
                    "input: {input}"
                );
            }

            // Followed by another clause
            for input in [
                "temurin-1.2.3 - temurin-2.0.0 || ^3",
                "temurin-1.2.3 - temurin-2.0.0||^3",
            ] {
                assert_eq!(
                    parse_semver_range(input).unwrap(),
                    Range {
                        clauses: vec![
                            Clause::Between(scoped("temurin", "1.2.3"), scoped("temurin", "2.0.0")),
                            Clause::Only(req("^3")),
                        ]
                    },
                    "input: {input}"
                );
            }
        }

        #[test]
        fn sets_clause_scope() {
            let mut clause = Clause::Only(req("^21"));
            clause.set_scope("temurin");

            assert_eq!(clause, Clause::Only(req("^temurin-21")));

            let mut clause = Clause::All(vec![req(">=17"), req("<21")]);
            clause.set_scope("temurin");

            assert_eq!(
                clause,
                Clause::All(vec![req(">=temurin-17"), req("<temurin-21")])
            );

            let mut clause = Clause::Between(ver("1.2.3"), ver("2.0.0"));
            clause.set_scope("temurin");

            assert_eq!(
                clause,
                Clause::Between(ver("temurin-1.2.3"), ver("temurin-2.0.0"))
            );
        }

        #[test]
        fn sets_range_scope() {
            // Applies to all clause types
            let mut range = parse_semver_range("^1 <1.5 || 2.0.0 - 3.0.0 || ~4").unwrap();
            range.set_scope("temurin");

            assert_eq!(
                range,
                Range {
                    clauses: vec![
                        Clause::All(vec![req("^temurin-1"), req("<temurin-1.5")]),
                        Clause::Between(ver("temurin-2.0.0"), ver("temurin-3.0.0")),
                        Clause::Only(req("~temurin-4")),
                    ]
                }
            );
            assert_eq!(range.get_scope(), Some("temurin"));

            // And parses back from its string form
            assert_eq!(parse_semver_range(range.to_string()).unwrap(), range);

            // Overwrites existing scopes
            let mut range = parse_semver_range("zulu-17 || zulu-21").unwrap();
            range.set_scope("temurin");

            assert_eq!(
                range,
                parse_semver_range("temurin-17 || temurin-21").unwrap()
            );

            // A wildcard range has no clauses to scope
            let mut range = parse_semver_range("*").unwrap();
            range.set_scope("temurin");

            assert_eq!(range, Range::default());
            assert_eq!(range.get_scope(), None);
        }
    }

    mod calver {
        use super::*;

        #[test]
        fn parses() {
            // Short years are expanded to 4 digits, from the year 2000
            for (input, year, month) in [
                ("2024-02", 2024, 2),
                ("2024-2", 2024, 2),
                ("2024-12", 2024, 12),
                ("224-3", 2224, 3),
                ("24-03", 2024, 3),
                ("04-10", 2004, 10),
            ] {
                assert_eq!(
                    parse_calver(input).unwrap(),
                    Version {
                        kind: VersionKind::Calendar,
                        major: year,
                        minor: month,
                        ..Default::default()
                    },
                    "input: {input}"
                );
            }
        }

        #[test]
        fn parses_day() {
            for (input, day) in [
                ("2024-02-1", 1),
                ("2024-02-01", 1),
                ("2024-02-09", 9),
                ("2024-02-18", 18),
                ("2024-02-26", 26),
                ("2024-02-30", 30),
                ("2024-02-31", 31),
            ] {
                assert_eq!(
                    parse_calver(input).unwrap(),
                    Version {
                        kind: VersionKind::Calendar,
                        major: 2024,
                        minor: 2,
                        patch: day,
                        ..Default::default()
                    },
                    "input: {input}"
                );
            }
        }

        #[test]
        fn errors_revision() {
            assert!(parse_calver("2024-01-05.1").is_err());
            assert!(Version::parse("2024-01-05.1").is_err());
        }

        #[test]
        fn rejects_dot_format() {
            // Calendar versions use "-" only; a "." separator is semver
            assert!(parse_calver("2024.02").is_err());
            assert!(parse_calver("2024.2.26").is_err());
            assert!(parse_calver("24.12").is_err());
        }

        #[test]
        fn parses_and_trims_whitespace() {
            assert_eq!(
                parse_calver("  2024-02  ").unwrap(),
                Version {
                    kind: VersionKind::Calendar,
                    major: 2024,
                    minor: 2,
                    ..Default::default()
                }
            );
        }

        #[test]
        fn parses_build() {
            assert_eq!(
                parse_calver("2024-02+build").unwrap(),
                Version {
                    kind: VersionKind::Calendar,
                    major: 2024,
                    minor: 2,
                    build: Some("build".into()),
                    ..Default::default()
                }
            );
        }

        #[test]
        fn parses_pre() {
            for (input, day, pre) in [
                ("2024-02-rc.1", 0, "rc.1"),
                ("2024-2-alpha", 0, "alpha"),
                ("2024-02-26-beta.1", 26, "beta.1"),
            ] {
                assert_eq!(
                    parse_calver(input).unwrap(),
                    Version {
                        kind: VersionKind::Calendar,
                        major: 2024,
                        minor: 2,
                        patch: day,
                        prerelease: Some(pre.into()),
                        ..Default::default()
                    },
                    "input: {input}"
                );
            }
        }

        #[test]
        fn parses_scope() {
            assert_eq!(
                parse_calver("node-2024-02").unwrap(),
                Version {
                    kind: VersionKind::Calendar,
                    scope: Some("node".into()),
                    major: 2024,
                    minor: 2,
                    ..Default::default()
                }
            );

            assert_eq!(
                parse_calver("foo-bar-2024-5-12").unwrap(),
                Version {
                    kind: VersionKind::Calendar,
                    scope: Some("foo-bar".into()),
                    major: 2024,
                    minor: 5,
                    patch: 12,
                    ..Default::default()
                }
            );

            // short year
            assert_eq!(
                parse_calver("foo_bar-24-1").unwrap(),
                Version {
                    kind: VersionKind::Calendar,
                    scope: Some("foo_bar".into()),
                    major: 2024,
                    minor: 1,
                    ..Default::default()
                }
            );

            // scope segment that looks like a version start
            assert_eq!(
                parse_calver("node-16-2024-02").unwrap(),
                Version {
                    kind: VersionKind::Calendar,
                    scope: Some("node-16".into()),
                    major: 2024,
                    minor: 2,
                    ..Default::default()
                }
            );
        }

        #[test]
        fn parses_scope_with_trailing_dash() {
            assert_eq!(
                parse_calver("foo--2024-02").unwrap(),
                Version {
                    kind: VersionKind::Calendar,
                    scope: Some("foo-".into()),
                    major: 2024,
                    minor: 2,
                    ..Default::default()
                }
            );
        }

        #[test]
        fn prefers_version_over_scope() {
            // The year is not extracted as a scope, even though
            // the string could also match as scope + year-month-pre
            assert_eq!(
                parse_calver("2024-05-1-alpha.1").unwrap(),
                Version {
                    kind: VersionKind::Calendar,
                    major: 2024,
                    minor: 5,
                    patch: 1,
                    prerelease: Some("alpha.1".into()),
                    ..Default::default()
                }
            );

            // And with a scope, the longest version match wins
            assert_eq!(
                parse_calver("foo-2024-05-1-alpha.1").unwrap(),
                Version {
                    kind: VersionKind::Calendar,
                    scope: Some("foo".into()),
                    major: 2024,
                    minor: 5,
                    patch: 1,
                    prerelease: Some("alpha.1".into()),
                    ..Default::default()
                }
            );
        }

        #[test]
        fn errors_incomplete() {
            assert!(parse_calver("").is_err());
            assert!(parse_calver("2024").is_err());
            assert!(parse_calver("24").is_err());
            assert!(parse_calver("2024-").is_err());
        }

        #[test]
        fn errors_year_too_short() {
            assert!(parse_calver("4-1").is_err());
            assert!(parse_calver("4.1").is_err());
            assert!(parse_calver("0-2-3").is_err());
        }

        #[test]
        fn errors_invalid_months() {
            assert!(parse_calver("2024-0").is_err());
            assert!(parse_calver("2024-00").is_err());
            assert!(parse_calver("2024-13").is_err());
            assert!(parse_calver("2024-20").is_err());
            assert!(parse_calver("2024-010").is_err());
        }

        #[test]
        fn errors_invalid_days() {
            assert!(parse_calver("2024-10-0").is_err());
            assert!(parse_calver("2024-10-00").is_err());
            assert!(parse_calver("2024-10-123").is_err());
            assert!(parse_calver("2024-10-023").is_err());
            assert!(parse_calver("2024-10-40").is_err());
            assert!(parse_calver("2024-10-50").is_err());
        }

        #[test]
        fn errors_invalid_micro() {
            assert!(parse_calver("2024_abc").is_err());
            assert!(parse_calver("2024-10_abc").is_err());
            assert!(parse_calver("2024-1-1_abc").is_err());
        }

        #[test]
        fn errors_scoped_partials() {
            assert!(parse_calver("node-2024").is_err());
            assert!(parse_calver("node-").is_err());
            assert!(parse_calver("foo-bar").is_err());
        }

        #[test]
        fn parses_v_prefix() {
            // A leading "v" or "V" is ignored
            for input in ["v2024-02", "V2024-02"] {
                assert_eq!(
                    parse_calver(input).unwrap(),
                    Version {
                        kind: VersionKind::Calendar,
                        major: 2024,
                        minor: 2,
                        ..Default::default()
                    },
                    "input: {input}"
                );
            }
        }
    }

    mod calver_req {
        use super::*;

        #[test]
        fn parses_wildcard() {
            for input in ["", "*", "  *  ", "x", "X"] {
                assert_eq!(
                    parse_calver_req(input).unwrap(),
                    Requirement {
                        kind: VersionKind::Calendar,
                        op: Op::Wildcard,
                        ..Default::default()
                    },
                    "input: {input:?}"
                );
            }
        }

        #[test]
        fn parses_partial() {
            // No operator defaults to a caret match, and short years
            // are expanded to 4 digits, from the year 2000
            for (input, year) in [("2000", 2000), ("224", 2224), ("24", 2024), ("00", 2000)] {
                assert_eq!(
                    parse_calver_req(input).unwrap(),
                    Requirement {
                        kind: VersionKind::Calendar,
                        major: Some(year),
                        ..Default::default()
                    },
                    "input: {input}"
                );
            }
        }

        #[test]
        fn parses() {
            for (input, year, month) in [
                ("2000-2", 2000, 2),
                ("2000-02", 2000, 2),
                ("2000-12", 2000, 12),
                ("224-3", 2224, 3),
                ("24-3", 2024, 3),
                ("04-10", 2004, 10),
            ] {
                assert_eq!(
                    parse_calver_req(input).unwrap(),
                    Requirement {
                        kind: VersionKind::Calendar,
                        major: Some(year),
                        minor: Some(month),
                        ..Default::default()
                    },
                    "input: {input}"
                );
            }
        }

        #[test]
        fn parses_day() {
            for (input, day) in [
                ("2024-1-1", 1),
                ("2024-1-09", 9),
                ("2024-1-18", 18),
                ("2024-1-31", 31),
            ] {
                assert_eq!(
                    parse_calver_req(input).unwrap(),
                    Requirement {
                        kind: VersionKind::Calendar,
                        major: Some(2024),
                        minor: Some(1),
                        patch: Some(day),
                        ..Default::default()
                    },
                    "input: {input}"
                );
            }
        }

        #[test]
        fn errors_invalid_months() {
            assert!(parse_calver_req("2000-0").is_err());
            assert!(parse_calver_req("2000-00").is_err());
            assert!(parse_calver_req("2000-13").is_err());
            assert!(parse_calver_req("2000-20").is_err());
            assert!(parse_calver_req("2000-2024").is_err());
        }

        #[test]
        fn errors_invalid_days() {
            assert!(parse_calver_req("2000-10-0").is_err());
            assert!(parse_calver_req("2000-10-00").is_err());
            assert!(parse_calver_req("2000-10-32").is_err());
            assert!(parse_calver_req("2000-10-40").is_err());
            assert!(parse_calver_req("2000-2-42").is_err());
            assert!(parse_calver_req("2000-1-32").is_err());
        }

        #[test]
        fn parses_part_wildcards() {
            // A wildcard part matches any value, and marks the
            // whole requirement as a wildcard match
            for (input, month, day) in [
                ("2000-*", None, None),
                ("2000-x", None, None),
                ("2000-X", None, None),
                ("2000-*-*", None, None),
                ("2000-2-*", Some(2), None),
                ("2000-2-x", Some(2), None),
            ] {
                assert_eq!(
                    parse_calver_req(input).unwrap(),
                    Requirement {
                        kind: VersionKind::Calendar,
                        op: Op::Wildcard,
                        major: Some(2000),
                        minor: month,
                        patch: day,
                        ..Default::default()
                    },
                    "input: {input}"
                );
            }
        }

        #[test]
        fn parses_ops() {
            for (input, op) in [
                ("=2000-10", Op::Exact),
                ("==2000-10", Op::Exact),
                ("!=2000-10", Op::NotEqual),
                (">2000-10", Op::Greater),
                (">=2000-10", Op::GreaterEq),
                ("<2000-10", Op::Less),
                ("<=2000-10", Op::LessEq),
                ("~2000-10", Op::Tilde),
                ("^2000-10", Op::Caret),
            ] {
                assert_eq!(
                    parse_calver_req(input).unwrap(),
                    Requirement {
                        kind: VersionKind::Calendar,
                        op,
                        major: Some(2000),
                        minor: Some(10),
                        ..Default::default()
                    },
                    "input: {input}"
                );
            }
        }

        #[test]
        fn parses_op_with_whitespace() {
            for (input, op) in [
                ("= 2000-10", Op::Exact),
                ("> 2000-10", Op::Greater),
                (">= 2000-10", Op::GreaterEq),
                ("<  2000-10", Op::Less),
                ("<=  2000-10", Op::LessEq),
                ("~ 2000-10", Op::Tilde),
                ("^ 2000-10", Op::Caret),
            ] {
                assert_eq!(
                    parse_calver_req(input).unwrap(),
                    Requirement {
                        kind: VersionKind::Calendar,
                        op,
                        major: Some(2000),
                        minor: Some(10),
                        ..Default::default()
                    },
                    "input: {input}"
                );
            }
        }

        #[test]
        fn parses_ops_with_partial() {
            assert_eq!(
                parse_calver_req(">=2000").unwrap(),
                Requirement {
                    kind: VersionKind::Calendar,
                    op: Op::GreaterEq,
                    major: Some(2000),
                    ..Default::default()
                }
            );

            assert_eq!(
                parse_calver_req("~24").unwrap(),
                Requirement {
                    kind: VersionKind::Calendar,
                    op: Op::Tilde,
                    major: Some(2024),
                    ..Default::default()
                }
            );

            // with a wildcard part
            assert_eq!(
                parse_calver_req(">=2000-x").unwrap(),
                Requirement {
                    kind: VersionKind::Calendar,
                    op: Op::GreaterEq,
                    major: Some(2000),
                    ..Default::default()
                }
            );

            // with a dash separator
            assert_eq!(
                parse_calver_req(">=2000-10").unwrap(),
                Requirement {
                    kind: VersionKind::Calendar,
                    op: Op::GreaterEq,
                    major: Some(2000),
                    minor: Some(10),
                    ..Default::default()
                }
            );
        }

        #[test]
        fn parses_pre() {
            assert_eq!(
                parse_calver_req("2000-10-rc.1").unwrap(),
                Requirement {
                    kind: VersionKind::Calendar,
                    major: Some(2000),
                    minor: Some(10),
                    prerelease: Some("rc.1".into()),
                    ..Default::default()
                }
            );

            assert_eq!(
                parse_calver_req("2024-2-3-beta.1").unwrap(),
                Requirement {
                    kind: VersionKind::Calendar,
                    major: Some(2024),
                    minor: Some(2),
                    patch: Some(3),
                    prerelease: Some("beta.1".into()),
                    ..Default::default()
                }
            );

            assert_eq!(
                parse_calver_req(">=2024-2-alpha").unwrap(),
                Requirement {
                    kind: VersionKind::Calendar,
                    op: Op::GreaterEq,
                    major: Some(2024),
                    minor: Some(2),
                    prerelease: Some("alpha".into()),
                    ..Default::default()
                }
            );
        }

        #[test]
        fn parses_and_trims_whitespace() {
            assert_eq!(
                parse_calver_req("  >= 2000-10  ").unwrap(),
                Requirement {
                    kind: VersionKind::Calendar,
                    op: Op::GreaterEq,
                    major: Some(2000),
                    minor: Some(10),
                    ..Default::default()
                }
            );
        }

        #[test]
        fn errors_missing_version() {
            assert!(parse_calver_req(">=").is_err());
            assert!(parse_calver_req("~").is_err());
            assert!(parse_calver_req("^").is_err());
            assert!(parse_calver_req("2000-").is_err());
            assert!(parse_calver_req("node-").is_err());
        }

        #[test]
        fn errors_invalid_ops() {
            assert!(parse_calver_req("=>2000").is_err());
            assert!(parse_calver_req(">>2000").is_err());
            assert!(parse_calver_req("!2000").is_err());
        }

        #[test]
        fn errors_interior_whitespace() {
            // Whitespace is only allowed after the operator
            assert!(parse_calver_req("2000 -2").is_err());
            assert!(parse_calver_req("2000- 2").is_err());
            assert!(parse_calver_req("> =2000").is_err());
        }

        #[test]
        fn errors_too_many_parts() {
            assert!(parse_calver_req("2000-1-2-3").is_err());
        }

        #[test]
        fn errors_year_too_long() {
            assert!(parse_calver_req("20000").is_err());
            assert!(parse_calver_req("20000.2").is_err());
        }

        #[test]
        fn errors_year_too_short() {
            assert!(parse_calver_req("0").is_err());
            assert!(parse_calver_req("4").is_err());
            assert!(parse_calver_req("4.1").is_err());
            assert!(parse_calver_req("4-1").is_err());
        }

        #[test]
        fn parses_and_ignores_build_metadata() {
            assert_eq!(
                parse_calver_req("2000-2+build").unwrap(),
                parse_calver_req("2000-2").unwrap()
            );
            assert_eq!(
                parse_calver_req(">=2024-2-alpha+build.5").unwrap(),
                parse_calver_req(">=2024-2-alpha").unwrap()
            );
        }

        #[test]
        fn errors_digit_pre() {
            // A calver pre-release must start with a letter
            assert!(parse_calver_req("2000-10-0").is_err());
        }

        #[test]
        fn parses_scope() {
            for (input, scope, year, month, day) in [
                ("node-2024-2", "node", 2024, Some(2), None),
                ("node-2024", "node", 2024, None, None),
                ("foo-bar-2024-5-12", "foo-bar", 2024, Some(5), Some(12)),
                ("foo_bar-24-1", "foo_bar", 2024, Some(1), None),
                ("node-16-2024-2", "node-16", 2024, Some(2), None),
            ] {
                assert_eq!(
                    parse_calver_req(input).unwrap(),
                    Requirement {
                        kind: VersionKind::Calendar,
                        scope: Some(scope.into()),
                        major: Some(year),
                        minor: month,
                        patch: day,
                        ..Default::default()
                    },
                    "input: {input}"
                );
            }
        }

        #[test]
        fn parses_scope_with_trailing_dash() {
            assert_eq!(
                parse_calver_req("foo--2024-2").unwrap(),
                Requirement {
                    kind: VersionKind::Calendar,
                    scope: Some("foo-".into()),
                    major: Some(2024),
                    minor: Some(2),
                    ..Default::default()
                }
            );
        }

        #[test]
        fn parses_scope_with_op() {
            assert_eq!(
                parse_calver_req(">=node-2024-2").unwrap(),
                Requirement {
                    kind: VersionKind::Calendar,
                    op: Op::GreaterEq,
                    scope: Some("node".into()),
                    major: Some(2024),
                    minor: Some(2),
                    ..Default::default()
                }
            );

            assert_eq!(
                parse_calver_req("~ node-24").unwrap(),
                Requirement {
                    kind: VersionKind::Calendar,
                    op: Op::Tilde,
                    scope: Some("node".into()),
                    major: Some(2024),
                    ..Default::default()
                }
            );
        }

        #[test]
        fn parses_scope_with_pre() {
            assert_eq!(
                parse_calver_req("temurin-2024-1-rc.2").unwrap(),
                Requirement {
                    kind: VersionKind::Calendar,
                    scope: Some("temurin".into()),
                    major: Some(2024),
                    minor: Some(1),
                    prerelease: Some("rc.2".into()),
                    ..Default::default()
                }
            );
        }

        #[test]
        fn parses_scope_with_wildcard() {
            for input in ["node-*", "node-x", "node-X"] {
                assert_eq!(
                    parse_calver_req(input).unwrap(),
                    Requirement {
                        kind: VersionKind::Calendar,
                        op: Op::Wildcard,
                        scope: Some("node".into()),
                        ..Default::default()
                    },
                    "input: {input}"
                );
            }
        }

        #[test]
        fn parses_v_prefix() {
            // A leading "v" or "V" is ignored
            assert_eq!(
                parse_calver_req("v2000-2").unwrap(),
                parse_calver_req("2000-2").unwrap()
            );
            assert_eq!(
                parse_calver_req(">=V2000-2").unwrap(),
                parse_calver_req(">=2000-2").unwrap()
            );
        }

        #[test]
        fn errors_multiple_reqs() {
            // Comma/space separated requirement lists are split upstream
            assert!(parse_calver_req("2000-2, 2001-2").is_err());
            assert!(parse_calver_req(">=2000-1 <2001-1").is_err());
        }
    }

    mod calver_range {
        use super::*;

        fn req(input: &str) -> Requirement {
            parse_calver_req(input).unwrap()
        }

        fn ver(input: &str) -> Box<Version> {
            Box::new(parse_calver(input).unwrap())
        }

        #[test]
        fn parses_single() {
            assert_eq!(
                parse_calver_range("~2000-2").unwrap(),
                Range {
                    clauses: vec![Clause::Only(Requirement {
                        kind: VersionKind::Calendar,
                        op: Op::Tilde,
                        major: Some(2000),
                        minor: Some(2),
                        ..Default::default()
                    })]
                }
            );

            assert_eq!(
                parse_calver_range("2024-1-15").unwrap(),
                Range {
                    clauses: vec![Clause::Only(req("2024-1-15"))]
                }
            );
        }

        #[test]
        fn parses_wildcard() {
            for input in ["", "*", "  *  ", "x", "X"] {
                assert_eq!(
                    parse_calver_range(input).unwrap(),
                    Range::default(),
                    "input: {input:?}"
                );
            }
        }

        #[test]
        fn parses_and() {
            // " ", "&&", and "," are supported
            for input in [
                "2000-2 && 2001-3",
                "2000-2, 2001-3",
                "2000-2,2001-3",
                "2000-2&&2001-3",
                "2000-2 2001-3",
                "2000-2  2001-3",
            ] {
                assert_eq!(
                    parse_calver_range(input).unwrap(),
                    Range {
                        clauses: vec![Clause::All(vec![req("2000-2"), req("2001-3")])]
                    },
                    "input: {input}"
                );
            }

            assert_eq!(
                parse_calver_range(">=2000-1 <2001-1").unwrap(),
                Range {
                    clauses: vec![Clause::All(vec![req(">=2000-1"), req("<2001-1")])]
                }
            );
        }

        #[test]
        fn parses_or() {
            assert_eq!(
                parse_calver_range("2000 || 2001 || 2002").unwrap(),
                Range {
                    clauses: vec![
                        Clause::Only(req("2000")),
                        Clause::Only(req("2001")),
                        Clause::Only(req("2002")),
                    ]
                }
            );

            assert_eq!(
                parse_calver_range("2000-2||2001-3").unwrap(),
                Range {
                    clauses: vec![Clause::Only(req("2000-2")), Clause::Only(req("2001-3"))]
                }
            );
        }

        #[test]
        fn parses_and_or() {
            assert_eq!(
                parse_calver_range(">=2000-1 && <2000-6 || >=2001, <2002 || 2003-x").unwrap(),
                Range {
                    clauses: vec![
                        Clause::All(vec![req(">=2000-1"), req("<2000-6")]),
                        Clause::All(vec![req(">=2001"), req("<2002")]),
                        Clause::Only(req("2003-x")),
                    ]
                }
            );
        }

        #[test]
        fn parses_full_reqs() {
            // Requirements keep their pre/scope support within ranges
            assert_eq!(
                parse_calver_range(">=2000-1-alpha && <2001-1 || node-16-2024-2").unwrap(),
                Range {
                    clauses: vec![
                        Clause::All(vec![req(">=2000-1-alpha"), req("<2001-1")]),
                        Clause::Only(req("node-16-2024-2")),
                    ]
                }
            );

            // Scoped requirements are not limited to the final clause
            assert_eq!(
                parse_calver_range("node-2000-2 || node-*").unwrap(),
                Range {
                    clauses: vec![
                        Clause::Only(req("node-2000-2")),
                        Clause::Only(req("node-*"))
                    ]
                }
            );
        }

        #[test]
        fn parses_and_trims_whitespace() {
            assert_eq!(
                parse_calver_range("  2000 || 2001  ").unwrap(),
                Range {
                    clauses: vec![Clause::Only(req("2000")), Clause::Only(req("2001"))]
                }
            );
        }

        #[test]
        fn parses_between() {
            for input in ["2000-2 - 2001-3", "2000-2  -  2001-3"] {
                assert_eq!(
                    parse_calver_range(input).unwrap(),
                    Range {
                        clauses: vec![Clause::Between(ver("2000-2"), ver("2001-3"))]
                    },
                    "input: {input}"
                );
            }

            // with days
            assert_eq!(
                parse_calver_range("2024-1-15 - 2024-6-30").unwrap(),
                Range {
                    clauses: vec![Clause::Between(ver("2024-1-15"), ver("2024-6-30"))]
                }
            );
        }

        #[test]
        fn parses_between_with_pre() {
            assert_eq!(
                parse_calver_range("2000-2-alpha - 2001-3-beta.1").unwrap(),
                Range {
                    clauses: vec![Clause::Between(ver("2000-2-alpha"), ver("2001-3-beta.1"))]
                }
            );
        }

        #[test]
        fn parses_between_with_or() {
            assert_eq!(
                parse_calver_range("2000-2 - 2001-3 || >=2002").unwrap(),
                Range {
                    clauses: vec![
                        Clause::Between(ver("2000-2"), ver("2001-3")),
                        Clause::Only(req(">=2002")),
                    ]
                }
            );

            assert_eq!(
                parse_calver_range("~2000 || 2000-2 - 2001-3").unwrap(),
                Range {
                    clauses: vec![
                        Clause::Only(req("~2000")),
                        Clause::Between(ver("2000-2"), ver("2001-3")),
                    ]
                }
            );
        }

        #[test]
        fn parses_scoped_between() {
            let scoped = |scope: &str, input: &str| {
                Box::new(Version {
                    scope: Some(scope.into()),
                    ..parse_calver(input).unwrap()
                })
            };

            for (input, lower, upper) in [
                (
                    "node-2000-2 - node-2001-3",
                    scoped("node", "2000-2"),
                    scoped("node", "2001-3"),
                ),
                (
                    "node-2000-2-1 - 2001-3",
                    scoped("node", "2000-2-1"),
                    ver("2001-3"),
                ),
                (
                    "2000-2 - node-2001-3",
                    ver("2000-2"),
                    scoped("node", "2001-3"),
                ),
                (
                    "foo-bar-2000-2-alpha - foo-bar-2001-3",
                    scoped("foo-bar", "2000-2-alpha"),
                    scoped("foo-bar", "2001-3"),
                ),
            ] {
                assert_eq!(
                    parse_calver_range(input).unwrap(),
                    Range {
                        clauses: vec![Clause::Between(lower, upper)]
                    },
                    "input: {input}"
                );
            }

            // Followed by another clause
            assert_eq!(
                parse_calver_range("node-2000-2 - node-2001-3 || >=2002").unwrap(),
                Range {
                    clauses: vec![
                        Clause::Between(scoped("node", "2000-2"), scoped("node", "2001-3")),
                        Clause::Only(req(">=2002")),
                    ]
                }
            );
        }

        #[test]
        fn parses_v_prefix() {
            // A leading "v" or "V" is ignored
            assert_eq!(
                parse_calver_range("v2000 || v2000-2 - V2001-3").unwrap(),
                Range {
                    clauses: vec![
                        Clause::Only(req("2000")),
                        Clause::Between(ver("2000-2"), ver("2001-3")),
                    ]
                }
            );
        }

        #[test]
        fn prefers_version_over_between() {
            // Without whitespace, hyphens are version separators
            assert_eq!(
                parse_calver_range("2000-2-3").unwrap(),
                Range {
                    clauses: vec![Clause::Only(req("2000-2-3"))]
                }
            );
        }

        #[test]
        fn errors_incomplete_clauses() {
            assert!(parse_calver_range("||").is_err());
            assert!(parse_calver_range("2000 ||").is_err());
            assert!(parse_calver_range("|| 2000").is_err());
            assert!(parse_calver_range("2000 &&").is_err());
            assert!(parse_calver_range("&& 2000").is_err());
            assert!(parse_calver_range("2000 && || 2001").is_err());
        }

        #[test]
        fn parses_many_ands() {
            for input in ["2000 && 2001 && 2002", "2000, 2001, 2002", "2000 2001 2002"] {
                assert_eq!(
                    parse_calver_range(input).unwrap(),
                    Range {
                        clauses: vec![Clause::All(vec![req("2000"), req("2001"), req("2002")])]
                    },
                    "input: {input}"
                );
            }
        }

        #[test]
        fn errors_invalid_separators() {
            assert!(parse_calver_range("2000 | 2001").is_err());
            assert!(parse_calver_range("2000 or 2001").is_err());
        }

        #[test]
        fn errors_between_with_partial_versions() {
            // Both sides must be fully qualified, requiring at least a month
            assert!(parse_calver_range("2000 - 2001").is_err());
            assert!(parse_calver_range("2000-2 - 2001").is_err());
            assert!(parse_calver_range("2000 - 2001-2").is_err());
            assert!(parse_calver_range("2000-2 - x").is_err());
        }

        #[test]
        fn errors_between_with_ops() {
            assert!(parse_calver_range("^2000-1 - 2001-1").is_err());
            assert!(parse_calver_range(">=2000-2 - 2001-3").is_err());
        }

        #[test]
        fn errors_between_with_and() {
            // A bounded range cannot be combined with an "and"
            assert!(parse_calver_range("2000-1 && 2000-2 - 2001-1").is_err());
            assert!(parse_calver_range("2000-2 - 2001-1 && <2002-1").is_err());
        }

        #[test]
        fn errors_between_incomplete() {
            assert!(parse_calver_range("2000-2 -").is_err());
            assert!(parse_calver_range("- 2001-3").is_err());
            assert!(parse_calver_range("2000-2 -2001-3").is_err());
            assert!(parse_calver_range("2000-2- 2001-3").is_err());
        }
    }

    // These go through the `parse` methods, and not the parser functions, as
    // they choose between the semantic and calendar parsers
    mod kinds {
        use super::*;

        fn ver(major: u32, minor: u32, patch: u32, pre: &str) -> Version {
            Version {
                prerelease: Some(pre.into()),
                ..Version::semantic(major, minor, patch)
            }
        }

        fn req(op: Op, major: u32, minor: u32, patch: u32, pre: &str) -> Requirement {
            Requirement {
                kind: VersionKind::Semantic,
                op,
                major: Some(major),
                minor: Some(minor),
                patch: Some(patch),
                prerelease: Some(pre.into()),
                ..Default::default()
            }
        }

        // (input, major, minor, patch, pre-release, displayed)
        const SEMVER_WITH_CALVER_LIKE_PRE: [(&str, u32, u32, u32, &str, &str); 15] = [
            // Published to npm, and found in lockfiles
            ("0.0.46-51", 0, 0, 46, "51", "0.0.46-51"),
            ("1.2.13-2024", 1, 2, 13, "2024", "1.2.13-2024"),
            ("1.0.0-24-01", 1, 0, 0, "24-01", "1.0.0-24-01"),
            (
                "1.0.0-2024-01-15",
                1,
                0,
                0,
                "2024-01-15",
                "1.0.0-2024-01-15",
            ),
            // The calendar version isn't directly after the semantic version
            ("19.0.0-rc-24-1", 19, 0, 0, "rc-24-1", "19.0.0-rc-24-1"),
            (
                "19.0.0-rc-2024-01-15",
                19,
                0,
                0,
                "rc-2024-01-15",
                "19.0.0-rc-2024-01-15",
            ),
            // A "v" prefix is ignored
            ("v1.2.13-51", 1, 2, 13, "51", "1.2.13-51"),
            ("V1.2.13-51", 1, 2, 13, "51", "1.2.13-51"),
            ("v1.0.0-24-01", 1, 0, 0, "24-01", "1.0.0-24-01"),
            (
                "v19.0.0-rc-2024-01-15",
                19,
                0,
                0,
                "rc-2024-01-15",
                "19.0.0-rc-2024-01-15",
            ),
            // The pre-release isn't read as the semantic version either
            ("1.2.3-5", 1, 2, 3, "5", "1.2.3-5"),
            ("v1.2.3-5", 1, 2, 3, "5", "1.2.3-5"),
            ("1.2.3-4.5.6", 1, 2, 3, "4.5.6", "1.2.3-4.5.6"),
            ("v1.2.3-4.5.6", 1, 2, 3, "4.5.6", "1.2.3-4.5.6"),
            ("v1.2.3-rc-4.5.6", 1, 2, 3, "rc-4.5.6", "1.2.3-rc-4.5.6"),
        ];

        #[test]
        fn version_with_calver_like_pre_is_semver() {
            for (input, major, minor, patch, pre, displayed) in SEMVER_WITH_CALVER_LIKE_PRE {
                let version = Version::parse(input).unwrap();

                assert_eq!(version, ver(major, minor, patch, pre), "input: {input}");
                assert_eq!(version.to_string(), displayed, "input: {input}");
            }
        }

        #[test]
        fn requirement_with_calver_like_pre_is_semver() {
            for (input, major, minor, patch, pre, displayed) in SEMVER_WITH_CALVER_LIKE_PRE {
                for (symbol, op) in [("^", Op::Caret), ("=", Op::Exact), (">=", Op::GreaterEq)] {
                    let input = format!("{symbol}{input}");
                    let actual = Requirement::parse(&input).unwrap();

                    assert_eq!(actual, req(op, major, minor, patch, pre), "input: {input}");
                    assert_eq!(
                        actual.to_string(),
                        format!("{symbol}{displayed}"),
                        "input: {input}"
                    );
                }
            }
        }

        #[test]
        fn range_with_calver_like_pre_is_semver() {
            for (input, major, minor, patch, pre, displayed) in SEMVER_WITH_CALVER_LIKE_PRE {
                let caret = req(Op::Caret, major, minor, patch, pre);
                let other = Requirement::parse("^99.0.0").unwrap();
                let version = ver(major, minor, patch, pre);

                for (input, clauses, displayed) in [
                    (
                        format!("^{input}"),
                        vec![Clause::Only(caret.clone())],
                        format!("^{displayed}"),
                    ),
                    (
                        format!("^{input} || ^99.0.0"),
                        vec![Clause::Only(caret.clone()), Clause::Only(other.clone())],
                        format!("^{displayed} || ^99.0.0"),
                    ),
                    (
                        format!("^99.0.0, ^{input}"),
                        vec![Clause::All(vec![other, caret])],
                        format!("^99.0.0 && ^{displayed}"),
                    ),
                    (
                        format!("{input} - {input}"),
                        vec![Clause::Between(
                            Box::new(version.clone()),
                            Box::new(version),
                        )],
                        format!("{displayed} - {displayed}"),
                    ),
                ] {
                    let range = Range::parse(&input).unwrap();

                    assert_eq!(range, Range { clauses }, "input: {input}");
                    assert_eq!(range.get_scope(), None, "input: {input}");
                    assert_eq!(range.to_string(), displayed, "input: {input}");
                }
            }
        }

        #[test]
        fn semver_with_calver_like_pre_keeps_revision_and_build() {
            let version = Version::parse("1.2.3.4-24-01+build.5").unwrap();

            assert_eq!(
                version,
                Version {
                    revision: Some(4),
                    build: Some("build.5".into()),
                    ..ver(1, 2, 3, "24-01")
                }
            );
            assert_eq!(version.to_string(), "1.2.3.4-24-01+build.5");

            let actual = Requirement::parse("^1.2.3.4-51").unwrap();

            assert_eq!(
                actual,
                Requirement {
                    revision: Some(4),
                    ..req(Op::Caret, 1, 2, 3, "51")
                }
            );
            assert_eq!(actual.to_string(), "^1.2.3.4-51");
        }

        #[test]
        fn requirement_matches_version_with_calver_like_pre() {
            for (input, ..) in SEMVER_WITH_CALVER_LIKE_PRE {
                let version = Version::parse(input).unwrap();

                for op in ["^", "="] {
                    let input = format!("{op}{input}");

                    assert!(
                        Requirement::parse(&input).unwrap().matches(&version),
                        "input: {input}"
                    );
                }
            }
        }

        #[test]
        fn keeps_scoped_and_unscoped_calver_versions() {
            for (input, scope, displayed) in [
                ("2024-01-15", None, "2024-01-15"),
                ("node-2024-01-15", Some("node"), "node-2024-01-15"),
                // A partial version can be the end of a scope
                (
                    "python-3.12-2024-01-15",
                    Some("python-3.12"),
                    "python-3.12-2024-01-15",
                ),
            ] {
                let version = Version::parse(input).unwrap();

                assert_eq!(
                    version,
                    Version {
                        scope: scope.map(Into::into),
                        ..Version::calendar(2024, 1, 15)
                    },
                    "input: {input}"
                );
                assert_eq!(version.to_string(), displayed, "input: {input}");
            }
        }

        #[test]
        fn keeps_scoped_and_unscoped_calver_requirements() {
            for (input, scope) in [
                ("^2024-01", None),
                ("^node-2024-01", Some("node")),
                ("^python-3.12-2024-01", Some("python-3.12")),
            ] {
                let expected = Requirement {
                    kind: VersionKind::Calendar,
                    op: Op::Caret,
                    scope: scope.map(Into::into),
                    major: Some(2024),
                    minor: Some(1),
                    ..Default::default()
                };
                let actual = Requirement::parse(input).unwrap();

                assert_eq!(actual, expected, "input: {input}");
                assert_eq!(actual.to_string(), input);

                let range = Range::parse(input).unwrap();

                assert_eq!(range.clauses, vec![Clause::Only(expected)]);
                assert_eq!(range.get_scope(), scope, "input: {input}");
                assert_eq!(range.to_string(), input);
            }
        }

        #[test]
        fn keeps_scoped_semver_versions() {
            for (input, pre) in [
                ("node-1.2.13-51", "51"),
                ("node-1.2.13-2024-01-15", "2024-01-15"),
            ] {
                let version = Version::parse(input).unwrap();

                assert_eq!(
                    version,
                    Version {
                        scope: Some("node".into()),
                        ..ver(1, 2, 13, pre)
                    },
                    "input: {input}"
                );
                assert_eq!(version.to_string(), input);
            }
        }

        #[test]
        fn keeps_scoped_semver_requirements() {
            for (input, expected) in [
                (
                    "^node-1.2.13-51",
                    Requirement {
                        scope: Some("node".into()),
                        ..req(Op::Caret, 1, 2, 13, "51")
                    },
                ),
                (
                    "^node-16-1.2",
                    Requirement {
                        kind: VersionKind::Semantic,
                        op: Op::Caret,
                        scope: Some("node-16".into()),
                        major: Some(1),
                        minor: Some(2),
                        ..Default::default()
                    },
                ),
            ] {
                let actual = Requirement::parse(input).unwrap();

                assert_eq!(actual, expected, "input: {input}");
                assert_eq!(actual.to_string(), input);

                let range = Range::parse(input).unwrap();

                assert_eq!(range.clauses, vec![Clause::Only(expected)]);
                assert_eq!(range.to_string(), input);
            }
        }
    }

    mod serde {
        use super::*;

        #[test]
        fn version_to_from_string() {
            for value in [
                "1.2.3",
                "node-1.2.3-alpha.1+build.5",
                "2024-02",
                "2024-02-26",
                "node-2024-02-alpha",
            ] {
                let version = Version::parse(value).unwrap();

                assert_eq!(
                    serde_json::to_string(&version).unwrap(),
                    format!("\"{value}\""),
                    "input: {value}"
                );
                assert_eq!(
                    serde_json::from_str::<Version>(&format!("\"{value}\"")).unwrap(),
                    version,
                    "input: {value}"
                );
            }
        }

        #[test]
        fn requirement_to_from_string() {
            for value in [
                "*",
                "=1",
                "=1.2.3",
                "1.*",
                ">=1.2",
                "~1",
                "^1.2.3-beta.1",
                "node-*",
                "=node-1.2",
                "=2000-02",
                ">=2000-02-03",
            ] {
                let req = Requirement::parse(value).unwrap();

                assert_eq!(
                    serde_json::to_string(&req).unwrap(),
                    format!("\"{value}\""),
                    "input: {value}"
                );
                assert_eq!(
                    serde_json::from_str::<Requirement>(&format!("\"{value}\"")).unwrap(),
                    req,
                    "input: {value}"
                );
            }
        }

        #[test]
        fn range_to_from_string() {
            for value in [
                "*",
                "=1.2.3",
                "^1 && <1.5",
                "^1 || ^2 || ~3",
                "1.2.3 - 2.3.4",
                "=2000-02 || =2001-03",
                "2000-02 - 2001-03",
            ] {
                let range = Range::parse(value).unwrap();

                assert_eq!(
                    serde_json::to_string(&range).unwrap(),
                    format!("\"{value}\""),
                    "input: {value}"
                );
                assert_eq!(
                    serde_json::from_str::<Range>(&format!("\"{value}\"")).unwrap(),
                    range,
                    "input: {value}"
                );
            }
        }

        #[test]
        fn serializes_normalized() {
            // Short years, zero-padding, wildcard parts, separators,
            // and v prefixes are normalized
            let version = Version::parse("24-1").unwrap();

            assert_eq!(serde_json::to_string(&version).unwrap(), "\"2024-01\"");

            let version = Version::parse("v1.2.3").unwrap();

            assert_eq!(serde_json::to_string(&version).unwrap(), "\"1.2.3\"");

            // Calendar month and day are zero-padded
            let version = Version::parse("2024-2-26").unwrap();

            assert_eq!(serde_json::to_string(&version).unwrap(), "\"2024-02-26\"");

            let req = Requirement::parse("1.x").unwrap();

            assert_eq!(serde_json::to_string(&req).unwrap(), "\"1.*\"");

            let req = Requirement::parse("=1.2.3+build").unwrap();

            assert_eq!(serde_json::to_string(&req).unwrap(), "\"=1.2.3\"");

            let range = Range::parse("^1, <1.5").unwrap();

            assert_eq!(serde_json::to_string(&range).unwrap(), "\"^1 && <1.5\"");

            let range = Range::parse("").unwrap();

            assert_eq!(serde_json::to_string(&range).unwrap(), "\"*\"");
        }
    }

    mod ordering {
        use super::*;
        use std::cmp::Ordering;
        use std::fmt::Debug;

        fn sorted<const N: usize>(inputs: [&str; N]) -> Vec<String> {
            let mut versions = inputs.map(|input| Version::parse(input).unwrap());
            versions.sort();
            versions.iter().map(ToString::to_string).collect()
        }

        fn req(input: &str) -> Requirement {
            Requirement::parse(input).unwrap()
        }

        fn range(input: &str) -> Range {
            Range::parse(input).unwrap()
        }

        fn sort_inputs<T: Ord, const N: usize>(
            parse: impl Fn(&str) -> T,
            inputs: [&'static str; N],
        ) -> Vec<&'static str> {
            let mut items = inputs.map(|input| (parse(input), input));
            items.sort_by(|lhs, rhs| lhs.0.cmp(&rhs.0));
            items.iter().map(|item| item.1).collect()
        }

        // Ordering must be total, and agree with equality
        #[track_caller]
        fn assert_total_order<T: Debug + Ord>(items: &[T]) {
            for a in items {
                for b in items {
                    assert_eq!(a.cmp(b) == Ordering::Equal, a == b, "{a:?} and {b:?}");
                    assert_eq!(a.cmp(b), b.cmp(a).reverse(), "{a:?} and {b:?}");

                    for c in items {
                        if a <= b && b <= c {
                            assert!(a <= c, "{a:?}, {b:?}, and {c:?}");
                        }
                    }
                }
            }
        }

        #[test]
        fn orders_versions() {
            assert_eq!(
                sorted(["10.0.0", "1.2.4", "2.0.0", "1.2.3", "1.10.0", "1.3.0"]),
                ["1.2.3", "1.2.4", "1.3.0", "1.10.0", "2.0.0", "10.0.0"]
            );
        }

        #[test]
        fn orders_revisions() {
            // An omitted revision is 0, and orders before an explicit 0
            // when the versions are otherwise equal
            assert_eq!(
                sorted([
                    "1.2.4",
                    "1.2.3.10",
                    "1.2.3.0",
                    "1.2.3",
                    "1.2.3.2",
                    "1.2.3.0-rc.1",
                    "1.2.3-rc.1",
                    "1.2.3.1",
                ]),
                [
                    "1.2.3-rc.1",
                    "1.2.3.0-rc.1",
                    "1.2.3",
                    "1.2.3.0",
                    "1.2.3.1",
                    "1.2.3.2",
                    "1.2.3.10",
                    "1.2.4"
                ]
            );

            // But they are not equal, so that both format as they were parsed
            assert_ne!(
                Version::parse("1.2.3").unwrap(),
                Version::parse("1.2.3.0").unwrap()
            );
        }

        #[test]
        fn orders_prereleases() {
            // The example ordering from the semver spec
            assert_eq!(
                sorted([
                    "1.0.0-beta.11",
                    "1.0.0",
                    "1.0.0-alpha.beta",
                    "1.0.0-rc.1",
                    "1.0.0-alpha.1",
                    "1.0.0-beta",
                    "1.0.0-alpha",
                    "1.0.0-beta.2",
                ]),
                [
                    "1.0.0-alpha",
                    "1.0.0-alpha.1",
                    "1.0.0-alpha.beta",
                    "1.0.0-beta",
                    "1.0.0-beta.2",
                    "1.0.0-beta.11",
                    "1.0.0-rc.1",
                    "1.0.0",
                ]
            );
        }

        #[test]
        fn orders_build_metadata() {
            // None sorts first, then numeric identifiers including
            // leading zeros, then alphanumeric identifiers
            assert_eq!(
                sorted([
                    "1.0.0+01",
                    "1.0.0+00",
                    "1.0.0+alpha",
                    "1.0.0",
                    "1.0.0+1",
                    "1.0.0+0",
                    "1.0.0+2",
                ]),
                [
                    "1.0.0",
                    "1.0.0+0",
                    "1.0.0+00",
                    "1.0.0+1",
                    "1.0.0+01",
                    "1.0.0+2",
                    "1.0.0+alpha",
                ]
            );
        }

        #[test]
        fn orders_calendar_versions() {
            assert_eq!(
                sorted(["2024-2", "2024-1-15", "2023-12-31", "2024-1"]),
                ["2023-12-31", "2024-01", "2024-01-15", "2024-02"]
            );
        }

        #[test]
        fn orders_kinds_and_scopes() {
            let ver = |input: &str| Version::parse(input).unwrap();

            // Kinds are ordered by their numbers, like when matching,
            // with the kind as a tiebreaker
            assert!(ver("1.0.0") < ver("2024-2"));
            assert!(ver("2024-2") < ver("2025.0.0"));
            assert!(ver("2024-2") < ver("2024.2.0"));

            // Unscoped versions group before scoped versions,
            // and scopes group before version numbers
            assert!(ver("1.0.0") < ver("aaa-1.0.0"));
            assert!(ver("aaa-2.0.0") < ver("bbb-1.0.0"));
        }

        #[test]
        fn orders_requirements() {
            // Omitted parts order first, then by version
            assert_eq!(
                sort_inputs(
                    req,
                    ["=1.3", "=1.2.3", "=1", "*", "=1.2.3-alpha", "=1.2", "1.x"]
                ),
                ["*", "=1", "1.x", "=1.2", "=1.2.3-alpha", "=1.2.3", "=1.3"]
            );

            // Then by operator, from the lowest matching versions to the highest
            assert_eq!(
                sort_inputs(
                    req,
                    [
                        ">1.2.3", ">=1.2.3", "^1.2.3", "~1.2.3", "=1.2.3", "!=1.2.3", "<=1.2.3",
                        "<1.2.3"
                    ]
                ),
                [
                    "<1.2.3", "<=1.2.3", "!=1.2.3", "=1.2.3", "~1.2.3", "^1.2.3", ">=1.2.3",
                    ">1.2.3"
                ]
            );

            // An omitted revision orders before any revision
            assert_eq!(
                sort_inputs(req, ["=1.2.4", "=1.2.3.1", "=1.2.3", "=1.2.3.0"]),
                ["=1.2.3", "=1.2.3.0", "=1.2.3.1", "=1.2.4"]
            );

            // Kinds are ordered by their numbers, with the kind as a tiebreaker
            assert!(req("=2000-2") < req("=2000-3"));
            assert!(req("=2.0") < req("=2000-2"));
            assert!(req("=2000-2") < req("=2000.2"));

            // Unscoped requirements group before scoped requirements
            assert!(req("=2") < req("=node-1"));
        }

        #[test]
        fn orders_ranges() {
            // Clauses are compared by their lowest requirements first, regardless
            // of the kind of clause, with an empty range first
            assert_eq!(
                sort_inputs(
                    range,
                    ["^2", "1.5.0 - 3.0.0", ">=1.2 <2", "", "^1", "<3 >=1.2"]
                ),
                ["", "^1", ">=1.2 <2", "<3 >=1.2", "1.5.0 - 3.0.0", "^2"]
            );

            // Clauses are compared from lowest to highest, regardless of the
            // written order, which is only used as a tiebreaker
            assert!(range("^3 || ^1") < range("^2"));
            assert!(range("^1") < range("^1 || ^3"));
            assert!(range("^1 || ^3") < range("^3 || ^1"));

            // A bounded range is compared like `>=lower && <=upper`, with
            // the kind of clause as a tiebreaker
            assert!(range(">=1.2.3 <=2.3.4") < range("1.2.3 - 2.3.4"));
            assert!(range("1.2.3 - 2.3.4") < range("1.2.4 - 2.0.0"));
        }

        #[test]
        fn orders_consistently() {
            assert_total_order(
                &[
                    "0.0.0",
                    "1.0.0",
                    "1.0.0-alpha",
                    "1.0.0+build",
                    "1.0.0-alpha+build",
                    "1.0.0.0",
                    "1.0.0.0-alpha",
                    "1.0.0.1",
                    "1.0.0.1+build",
                    "10.0.0",
                    "2024-2",
                    "2024-02-01",
                    "2024.2.0",
                    "node-1.0.0",
                    "node-2024-2",
                ]
                .map(|input| Version::parse(input).unwrap()),
            );

            assert_total_order(
                &[
                    "*",
                    "=1",
                    "1.x",
                    "1",
                    "^1",
                    "~1",
                    ">1",
                    ">=1",
                    "<1",
                    "<=1",
                    "=1.2",
                    "=1.2.3",
                    "=1.2.3-alpha",
                    ">1.2.3-alpha",
                    "=1.2.3.0",
                    "=1.2.3.1",
                    ">=1.2.3.1-alpha",
                    "1.2.3.*",
                    "^0.0.3",
                    "~2024-2",
                    "~2024.2",
                    "=node-1",
                ]
                .map(req),
            );

            let ranges = [
                "",
                "^1",
                "^1 || ^3",
                "^3 || ^1",
                ">=1.2 <2",
                "<2 >=1.2",
                ">=1.2.3 <=2.3.4",
                "1.2.3 - 2.3.4",
                "1.2.3+build - 2.3.4",
                ">=node-1.2 <node-2",
                "2000-2 - 2001-3",
            ]
            .map(range);

            // Including shapes that are not parsed, like a single "all" requirement
            let mut clauses = ranges
                .iter()
                .flat_map(|range| range.clauses.clone())
                .collect::<Vec<_>>();
            clauses.push(Clause::All(vec![req("^1")]));
            clauses.push(Clause::All(vec![]));

            assert_total_order(&clauses);
            assert_total_order(&ranges);
        }
    }

    mod matches {
        use super::*;

        fn ver(input: &str) -> Version {
            Version::parse(input).unwrap()
        }

        fn req(input: &str) -> Requirement {
            Requirement::parse(input).unwrap()
        }

        fn range(input: &str) -> Range {
            Range::parse(input).unwrap()
        }

        #[test]
        fn matches_wildcard() {
            assert!(req("*").matches(&ver("1.2.3")));
            assert!(req("*").matches(&ver("2024-2")));

            // Except pre-releases
            assert!(!req("*").matches(&ver("1.2.3-alpha")));

            // Same for an empty range
            assert!(range("").matches(&ver("1.2.3")));
            assert!(!range("").matches(&ver("1.2.3-alpha")));
        }

        #[test]
        fn matches_exact() {
            assert!(req("=1.2.3").matches(&ver("1.2.3")));
            assert!(!req("=1.2.3").matches(&ver("1.2.4")));

            // A partial matches any omitted part
            assert!(req("=1.2").matches(&ver("1.2.9")));
            assert!(!req("=1.2").matches(&ver("1.3.0")));

            // Build metadata is ignored
            assert!(req("=1.2.3").matches(&ver("1.2.3+build")));
        }

        #[test]
        fn matches_revisions_exactly() {
            assert!(req("=18.0.2.1").matches(&ver("18.0.2.1")));
            assert!(!req("=18.0.2.1").matches(&ver("18.0.2.2")));
            assert!(!req("=18.0.2.1").matches(&ver("18.0.2")));

            // An omitted revision is the same as 0
            assert!(req("=18.0.2.0").matches(&ver("18.0.2")));
            assert!(req("=18.0.2.0").matches(&ver("18.0.2.0")));

            // A requirement without a revision matches any revision
            assert!(req("=18.0.2").matches(&ver("18.0.2.1")));
            assert!(req("18.0.2.*").matches(&ver("18.0.2.1")));
            assert!(req("18.0.2.*").matches(&ver("18.0.2")));
            assert!(!req("18.0.2.*").matches(&ver("18.0.3")));
            assert!(req("temurin-18.0.2").matches(&ver("temurin-18.0.2.1")));

            // Unless it has a pre-release, as it then refers to a single version
            assert!(req("=1.2.3-rc.1").matches(&ver("1.2.3.0-rc.1")));
            assert!(!req("=1.2.3-rc.1").matches(&ver("1.2.3.1-rc.1")));
        }

        #[test]
        fn matches_revisions_greater_and_less() {
            assert!(req(">18.0.2.1").matches(&ver("18.0.2.2")));
            assert!(req(">18.0.2.1").matches(&ver("18.0.3")));
            assert!(!req(">18.0.2.1").matches(&ver("18.0.2.1")));
            assert!(req(">=18.0.2.1").matches(&ver("18.0.2.1")));

            // A requirement without a revision only matches beyond its revisions
            assert!(!req(">18.0.2").matches(&ver("18.0.2.1")));
            assert!(req(">18.0.2").matches(&ver("18.0.3")));
            assert!(req(">=18.0.2").matches(&ver("18.0.2.1")));
            assert!(req("<=18.0.2").matches(&ver("18.0.2.1")));

            assert!(req("<18.0.2.1").matches(&ver("18.0.2")));
            assert!(req("<18.0.2.1").matches(&ver("18.0.2.0")));
            assert!(!req("<18.0.2.1").matches(&ver("18.0.2.1")));
            assert!(!req("<18.0.2").matches(&ver("18.0.2.1")));
            assert!(req("<18.0.2").matches(&ver("18.0.1.9")));

            // But still matches pre-releases on the same version numbers
            let range = range(">=1.2.3-alpha <1.2.3");

            assert!(range.matches(&ver("1.2.3-beta")));
            assert!(range.matches(&ver("1.2.3.0-beta")));
            assert!(!range.matches(&ver("1.2.3.1-beta")));
        }

        #[test]
        fn matches_revisions_tilde_and_caret() {
            assert!(req("~18.0.2").matches(&ver("18.0.2.1")));
            assert!(req("~1.2.3.4").matches(&ver("1.2.3.5")));
            assert!(req("~1.2.3.4").matches(&ver("1.2.9")));
            assert!(!req("~1.2.3.4").matches(&ver("1.2.3.3")));
            assert!(!req("~1.2.3.4").matches(&ver("1.3.0")));

            assert!(req("^1.2.3.4").matches(&ver("1.9.0")));
            assert!(req("^1.2.3.4").matches(&ver("1.2.3.5")));
            assert!(!req("^1.2.3.4").matches(&ver("1.2.3.3")));
            assert!(!req("^1.2.3.4").matches(&ver("2.0.0")));

            // A zero major and minor locks the patch, but not the revision
            assert!(req("^0.0.3").matches(&ver("0.0.3.7")));
            assert!(req("^0.0.3.4").matches(&ver("0.0.3.5")));
            assert!(!req("^0.0.3.4").matches(&ver("0.0.3.3")));
            assert!(!req("^0.0.3.4").matches(&ver("0.0.4")));

            // A zero major, minor, and patch locks the revision
            assert!(req("^0.0.0.4").matches(&ver("0.0.0.4")));
            assert!(!req("^0.0.0.4").matches(&ver("0.0.0.5")));
            assert!(req("^0.0.0").matches(&ver("0.0.0.5")));
        }

        #[test]
        fn matches_revisions_prereleases() {
            assert!(req(">=1.2.3.4-rc.1").matches(&ver("1.2.3.4-rc.2")));
            assert!(req(">=1.2.3.4-rc.1").matches(&ver("1.2.3.4")));
            assert!(req(">=1.2.3.4-rc.1").matches(&ver("1.2.3.5")));

            // A pre-release only matches on the same revision
            assert!(!req(">=1.2.3.4-rc.1").matches(&ver("1.2.3.5-rc.1")));
            assert!(req(">=1.2.3-rc.1").matches(&ver("1.2.3.0-rc.2")));
            assert!(!req(">=1.2.3-rc.1").matches(&ver("1.2.3.1-rc.2")));
        }

        #[test]
        fn matches_revisions_not_equal_and_between() {
            // A requirement without a revision excludes all of its revisions
            assert!(!req("!=18.0.2").matches(&ver("18.0.2.1")));
            assert!(req("!=18.0.2.1").matches(&ver("18.0.2")));
            assert!(req("!=18.0.2.1").matches(&ver("18.0.2.2")));
            assert!(!req("!=18.0.2.0").matches(&ver("18.0.2")));

            // A bound without a revision includes all of its revisions
            let between = range("18.0.2 - 18.0.3");

            assert!(between.matches(&ver("18.0.2.0")));
            assert!(between.matches(&ver("18.0.3.1")));
            assert!(!between.matches(&ver("18.0.4")));
            assert!(!range("18.0.2.1 - 18.0.3").matches(&ver("18.0.2")));
        }

        #[test]
        fn matches_not_equal() {
            assert!(req("!=1.2.3").matches(&ver("1.2.4")));
            assert!(req("!=1.2.3").matches(&ver("0.0.0")));
            assert!(!req("!=1.2.3").matches(&ver("1.2.3")));

            // Build metadata is ignored
            assert!(!req("!=1.2.3").matches(&ver("1.2.3+build")));

            // A partial excludes every version with the defined parts
            assert!(!req("!=1.2").matches(&ver("1.2.0")));
            assert!(!req("!=1.2").matches(&ver("1.2.9")));
            assert!(req("!=1.2").matches(&ver("1.3.0")));
            assert!(req("!=1.2").matches(&ver("1.1.9")));
            assert!(!req("!=1").matches(&ver("1.9.9")));
            assert!(req("!=1").matches(&ver("2.0.0")));
            assert!(!req("!=1.*").matches(&ver("1.9.9")));

            // A wildcard excludes every version
            assert!(!req("!=*").matches(&ver("1.2.3")));

            // A scoped requirement only matches the same scope
            assert!(req("!=node-1.2.3").matches(&ver("node-1.2.4")));
            assert!(!req("!=node-1.2.3").matches(&ver("node-1.2.3")));
            assert!(!req("!=node-1.2.3").matches(&ver("1.2.4")));

            assert!(req("!=2024-2").matches(&ver("2024-3-1")));
            assert!(!req("!=2024-2").matches(&ver("2024-2-15")));
        }

        #[test]
        fn matches_not_equal_prereleases() {
            // An exclusion never opts into pre-releases, including
            // when it excludes a pre-release
            assert!(!req("!=1.2.3").matches(&ver("1.2.4-alpha")));
            assert!(!req("!=1.2.3-alpha").matches(&ver("1.2.3-beta")));
            assert!(!range(">=1.0, !=1.2.3-alpha").matches(&ver("1.2.3-beta")));

            // While another requirement in the clause still can
            let clause = range(">=1.2.3-alpha, !=1.2.3-beta");

            assert!(clause.matches(&ver("1.2.3-alpha")));
            assert!(!clause.matches(&ver("1.2.3-beta")));
            assert!(clause.matches(&ver("1.2.3-beta.1")));
            assert!(clause.matches(&ver("1.2.3")));

            // A release exclusion doesn't exclude its pre-releases
            assert!(range(">=1.2.3-alpha, !=1.2.3").matches(&ver("1.2.3-beta")));
            assert!(!range(">=1.2.3-alpha, !=1.2.3").matches(&ver("1.2.3")));

            // And neither does a partial one, as `=1.2` doesn't match them either
            assert!(range(">=1.2.0-alpha, !=1.2").matches(&ver("1.2.0-beta")));
            assert!(!range(">=1.2.0-alpha, =1.2").matches(&ver("1.2.0-beta")));
            assert!(!range(">=1.2.0-alpha, !=1.2").matches(&ver("1.2.0")));
        }

        #[test]
        fn matches_not_equal_clauses() {
            let clause = range(">=1.0, !=1.2.3, !=1.4");

            assert!(clause.matches(&ver("1.0.0")));
            assert!(clause.matches(&ver("1.2.4")));
            assert!(clause.matches(&ver("1.5.0")));
            assert!(!clause.matches(&ver("0.9.0")));
            assert!(!clause.matches(&ver("1.2.3")));
            assert!(!clause.matches(&ver("1.4.2")));

            // Either side of an or
            assert!(range("!=1.2.3 || =1.2.3").matches(&ver("1.2.3")));
        }

        #[test]
        fn matches_greater_and_less() {
            assert!(req(">1.2.3").matches(&ver("1.2.4")));
            assert!(!req(">1.2.3").matches(&ver("1.2.3")));

            // A partial only matches beyond the specified parts
            assert!(req(">1").matches(&ver("2.0.0")));
            assert!(!req(">1").matches(&ver("1.5.0")));

            assert!(req(">=1.2").matches(&ver("1.2.0")));
            assert!(req("<2").matches(&ver("1.9.9")));
            assert!(!req("<2").matches(&ver("2.0.0")));
            assert!(req("<=1.2").matches(&ver("1.2.9")));
        }

        #[test]
        fn matches_tilde() {
            assert!(req("~1.2.3").matches(&ver("1.2.9")));
            assert!(!req("~1.2.3").matches(&ver("1.2.2")));
            assert!(!req("~1.2.3").matches(&ver("1.3.0")));

            assert!(req("~1.2").matches(&ver("1.2.9")));
            assert!(!req("~1.2").matches(&ver("1.3.0")));

            assert!(req("~1").matches(&ver("1.9.0")));
            assert!(!req("~1").matches(&ver("2.0.0")));
        }

        #[test]
        fn matches_caret() {
            assert!(req("^1.2.3").matches(&ver("1.9.9")));
            assert!(!req("^1.2.3").matches(&ver("1.2.2")));
            assert!(!req("^1.2.3").matches(&ver("2.0.0")));

            // A zero major locks the minor
            assert!(req("^0.2.3").matches(&ver("0.2.9")));
            assert!(!req("^0.2.3").matches(&ver("0.3.0")));

            // A zero major and minor locks the patch
            assert!(req("^0.0.3").matches(&ver("0.0.3")));
            assert!(!req("^0.0.3").matches(&ver("0.0.4")));

            assert!(req("^0").matches(&ver("0.9.9")));
            assert!(!req("^0").matches(&ver("1.0.0")));
        }

        #[test]
        fn matches_prereleases() {
            // A pre-release only matches when the requirement has a
            // pre-release on the same version numbers
            assert!(req(">=1.2.3-alpha").matches(&ver("1.2.3-beta")));
            assert!(req(">=1.2.3-alpha").matches(&ver("1.2.3")));
            assert!(req(">=1.2.3-alpha").matches(&ver("1.2.4")));
            assert!(!req(">=1.2.3-alpha").matches(&ver("1.2.4-beta")));

            assert!(req("=1.2.3-alpha").matches(&ver("1.2.3-alpha")));
            assert!(!req("=1.2.3").matches(&ver("1.2.3-alpha")));
        }

        #[test]
        fn matches_scopes() {
            // A scoped requirement only matches the same scope
            assert!(req("node-*").matches(&ver("node-1.2.3")));
            assert!(!req("node-*").matches(&ver("1.2.3")));
            assert!(!req("node-*").matches(&ver("bun-1.2.3")));

            // An unscoped requirement matches any scope
            assert!(req("^1").matches(&ver("node-1.2.3")));
        }

        #[test]
        fn matches_calver() {
            assert!(req("~2024-2").matches(&ver("2024-2-15")));
            assert!(!req("~2024-2").matches(&ver("2024-3-1")));

            assert!(req("=2024-2").matches(&ver("2024-2-9")));
            assert!(req(">=2024-6").matches(&ver("2024-6-1")));
            assert!(!req(">=2024-6").matches(&ver("2024-5-31")));

            // The kind is ignored when matching
            assert!(req("~2024.2").matches(&ver("2024-2-15")));
        }

        #[test]
        fn matches_and_clauses() {
            let and = range(">=1.2.3-alpha && <2");

            // Pre-release compatibility is satisfied clause-wide
            assert!(and.matches(&ver("1.2.3-alpha")));
            assert!(and.matches(&ver("1.5.0")));
            assert!(!and.matches(&ver("1.2.2")));
            assert!(!and.matches(&ver("2.0.0")));
        }

        #[test]
        fn matches_between_clauses() {
            let between = range("1.2.3 - 2.3.4");

            // Inclusive on both ends
            assert!(between.matches(&ver("1.2.3")));
            assert!(between.matches(&ver("2.0.0")));
            assert!(between.matches(&ver("2.3.4")));
            assert!(!between.matches(&ver("1.2.2")));
            assert!(!between.matches(&ver("2.3.5")));
            assert!(!between.matches(&ver("1.5.0-beta")));

            // Unless a bound has a pre-release on the same version
            assert!(range("1.2.3-alpha - 2.0.0").matches(&ver("1.2.3-beta")));
        }

        #[test]
        fn matches_between_calver_clauses() {
            let between = range("2000-2 - 2001-3");

            // A day-less bound is month-granular
            assert!(between.matches(&ver("2000-2-1")));
            assert!(between.matches(&ver("2001-3-15")));
            assert!(!between.matches(&ver("2000-1-31")));
            assert!(!between.matches(&ver("2001-4-1")));
        }

        #[test]
        fn matches_scoped_between_clauses() {
            let between = range("node-1.2.3 - node-2.0.0");

            assert!(between.matches(&ver("node-1.2.3")));
            assert!(between.matches(&ver("node-2.0.0")));
            assert!(!between.matches(&ver("node-2.0.1")));

            // Only matches the same scope
            assert!(!between.matches(&ver("1.5.0")));
            assert!(!between.matches(&ver("bun-1.5.0")));

            // Including when only one bound is scoped
            assert!(range("node-1.2.3 - 2.0.0").matches(&ver("node-1.5.0")));
            assert!(!range("node-1.2.3 - 2.0.0").matches(&ver("1.5.0")));

            let between = range("node-2000-2 - node-2001-3");

            assert!(between.matches(&ver("node-2000-6-15")));
            assert!(!between.matches(&ver("2000-6-15")));
        }

        #[test]
        fn matches_or_clauses() {
            let or = range("^1 || ^2");

            assert!(or.matches(&ver("1.5.0")));
            assert!(or.matches(&ver("2.5.0")));
            assert!(!or.matches(&ver("3.0.0")));
        }
    }

    mod matches_req {
        use super::*;

        fn req(input: &str) -> Requirement {
            Requirement::parse(input).unwrap()
        }

        fn range(input: &str) -> Range {
            Range::parse(input).unwrap()
        }

        #[test]
        fn matches_wildcard() {
            assert!(range("").matches_req(&req("1.2")));
            assert!(range("").matches_req(&req("<1")));
            assert!(range("^1").matches_req(&req("*")));

            // Except pre-releases
            assert!(!range("").matches_req(&req("=1.2.3-alpha")));
        }

        #[test]
        fn matches_overlaps() {
            // Only part of the requirement needs to overlap
            assert!(range(">=1.2.5").matches_req(&req("1.2")));
            assert!(range("^1").matches_req(&req(">=1.5")));
            assert!(range("<=1.2.0").matches_req(&req("~1.2")));

            assert!(!range(">=1.3").matches_req(&req("~1.2")));
            assert!(!range("^1").matches_req(&req(">=2")));
            assert!(!range("<1.2").matches_req(&req("~1.2")));
        }

        #[test]
        fn matches_exclusive_bounds() {
            assert!(range(">1.2.3").matches_req(&req("<=1.2.4")));
            assert!(!range(">1.2.3").matches_req(&req("<=1.2.3")));
            assert!(!range(">1.2").matches_req(&req("=1.2")));

            // No release exists between the bounds
            assert!(!range(">1.2.3 <1.2.4").matches_req(&req("*")));

            // The version after the bound carries into the next part
            assert!(range(">1.4294967295").matches_req(&req("<3")));
        }

        #[test]
        fn matches_prereleases() {
            assert!(range("=1.2.3-alpha").matches_req(&req("=1.2.3-alpha")));
            assert!(range(">=1.2.3-alpha <1.2.3").matches_req(&req("=1.2.3-beta")));
            assert!(!range(">=1.2.3-alpha <1.2.3").matches_req(&req("=1.2.4-beta")));

            // Only shares a pre-release after the exclusive bound
            assert!(range(">1.2.3-alpha <1.2.3").matches_req(&req(">=1.2.3-alpha")));
            assert!(!range(">1.2.3-alpha <1.2.3").matches_req(&req("=1.2.3-alpha")));

            // Only shares the lowest possible pre-release, like "1.2.3-0"
            assert!(range(">1.2.2 <1.2.3-alpha").matches_req(&req("<=1.2.3-alpha")));

            // Both sides must opt into pre-releases
            assert!(!range("^1").matches_req(&req("=1.2.3-alpha")));
            assert!(!range("=1.2.3-alpha").matches_req(&req("^1")));
        }

        #[test]
        fn matches_scopes() {
            assert!(range(">=node-1").matches_req(&req("node-1.5")));
            assert!(!range(">=node-1").matches_req(&req("bun-1.5")));

            // An unscoped requirement matches any scope
            assert!(range(">=node-1").matches_req(&req("1.5")));
            assert!(range(">=1").matches_req(&req("node-1.5")));

            // Unless the clause's requirements disagree
            assert!(!range(">=node-1 <bun-2").matches_req(&req("1.5")));

            // A partially scoped between only matches the scoped bound's scope
            assert!(range("node-1.2.3 - 2.0.0").matches_req(&req("*")));
            assert!(range("1.2.3 - node-2.0.0").matches_req(&req("^1")));
            assert!(!range("node-1.2.3 - 2.0.0").matches_req(&req("bun-1")));
        }

        #[test]
        fn matches_calver() {
            assert!(range(">=2024-6").matches_req(&req("~2024-6")));
            assert!(range(">=2024-6").matches_req(&req("~2024")));
            assert!(!range(">=2024-6").matches_req(&req("~2024-5")));
        }

        #[test]
        fn matches_between_clauses() {
            let between = range("1.2.3 - 2.3.4");

            // Inclusive on both ends
            assert!(between.matches_req(&req("<=1.2.3")));
            assert!(between.matches_req(&req(">=2.3.4")));
            assert!(between.matches_req(&req("^2")));
            assert!(!between.matches_req(&req("<1.2.3")));
            assert!(!between.matches_req(&req(">2.3.4")));
        }

        #[test]
        fn matches_not_equal() {
            // A shared version may be right after the excluded version
            assert!(range("!=1.2.3").matches_req(&req("~1.2.3")));
            assert!(range(">=1.2.3, !=1.2.3").matches_req(&req("<=1.2.4")));
            assert!(!range(">=1.2.3, !=1.2.3").matches_req(&req("<=1.2.3")));
            assert!(!range("!=1.2.3").matches_req(&req("=1.2.3")));
            assert!(range("^1").matches_req(&req("!=1.2.3")));

            // Or after the excluded parts of a partial
            assert!(range("!=1.2").matches_req(&req(">=1.2")));
            assert!(!range("!=1.2").matches_req(&req("~1.2")));
            assert!(range(">=1.2, !=1.2, !=1.3").matches_req(&req("^1")));
            assert!(!range(">=1.2, !=1.2, !=1.3").matches_req(&req("<1.4")));

            // Which never opts into pre-releases, so only releases are shared
            assert!(!range("!=1.2.3-alpha").matches_req(&req("=1.2.3-beta")));
            assert!(!range("=1.2.3-beta").matches_req(&req("!=1.2.3-alpha")));
            assert!(range("^1").matches_req(&req("!=1.2.3-alpha")));
            assert!(range(">=1.2.3-alpha, !=1.2.3-alpha").matches_req(&req("=1.2.3-beta")));
        }

        #[test]
        fn matches_or_clauses() {
            let or = range("^1 || ^3");

            assert!(or.matches_req(&req(">=2.5")));
            assert!(or.matches_req(&req("<2")));
            assert!(!or.matches_req(&req("~2")));
        }

        // Verify against a brute force search for a shared version, in which
        // the grid includes every version that a match may be found on
        #[test]
        fn matches_same_as_shared_versions() {
            let ranges = [
                "",
                "*",
                "1.2",
                "=1.2.3",
                ">1",
                ">1.2",
                ">1.2.3",
                ">=1.2",
                "<2",
                "<1.2.3",
                "<=1.2",
                "~1.2.3",
                "^0.2.3",
                "^0.0.3",
                "^1.2",
                ">=1.2.3-alpha",
                "=1.2.3-beta",
                ">1.2.3-alpha <1.2.3",
                ">1.2.2 <1.2.3-alpha",
                ">=1.2 <1.3 || >=3",
                ">1.2.3 <1.2.4",
                "1.2.3-alpha - 2.0.0",
                "1.2.3 - 2.3.1-beta",
                ">=node-1",
                ">=node-1 <bun-2",
                "node-1.2.3 - node-2.3.1",
                "node-1.2.3 - 2.0.0",
                "!=1.2.3",
                "!=1.2",
                "!=0",
                ">=1.2 !=1.2.0 !=1.2.1",
                ">=1.2.3 !=1.2.3 <1.2.4",
                ">=1.2.3-alpha !=1.2.3-alpha",
                ">=1.2.3-alpha !=1.2.3-alpha.0 <1.2.3",
                "!=1.2.3-beta",
                ">=node-1 !=node-1.2",
                "=1.2.3.1",
                ">1.2.3.1",
                ">1.2.3",
                ">=1.2.3.1 <1.2.4",
                "!=1.2.3.1",
                "~1.2.3.1",
                "^0.0.3.1",
                "^0.0.0.1",
                "1.2.3.*",
                ">=1.2.3.1-alpha",
                "=1.2.3.0-beta",
                ">=1.2.3.1-alpha <1.2.3.1",
                "1.2.3.1 - 1.2.4.1",
            ];

            let reqs = [
                "*",
                "0",
                "1",
                "1.2",
                "=1.2",
                "=1.2.3",
                "=1.2.3-alpha",
                "=1.2.3-beta",
                ">=1.2.3-beta",
                ">1.2.3-alpha",
                "<=1.2.3-alpha",
                ">2",
                ">1.2.3",
                "<1.2.3",
                "<=1.2",
                "~1.2.4",
                "^0.2",
                "^0.0.3",
                "^2",
                "2.3.1-alpha",
                "node-1.3",
                "bun-1",
                "!=0.0.0",
                "!=1.2.3",
                "!=1.2",
                "!=2",
                "!=1.2.3-alpha",
                "!=node-1.2",
                "=1.2.3.1",
                ">1.2.3.0",
                "<1.2.3.1",
                "<=1.2.3",
                "1.2.3.*",
                "=1.2.3.1-alpha",
                ">=1.2.3.0-beta",
                "!=1.2.3.1",
                "^0.0.0.1",
            ];

            let mut versions = vec![];

            for scope in [None, Some("node"), Some("bun")] {
                for major in 0..=4 {
                    for minor in 0..=4 {
                        for patch in 0..=4 {
                            for revision in [None, Some(0), Some(1), Some(2)] {
                                for pre in [
                                    None,
                                    Some("0"),
                                    Some("alpha"),
                                    Some("alpha.0"),
                                    Some("beta"),
                                    Some("beta.0"),
                                ] {
                                    versions.push(Version {
                                        scope: scope.map(Into::into),
                                        revision,
                                        prerelease: pre.map(Into::into),
                                        ..Version::new(major, minor, patch)
                                    });
                                }
                            }
                        }
                    }
                }
            }

            for range_input in ranges {
                let range = range(range_input);

                for req_input in reqs {
                    let req = req(req_input);
                    let shared = versions
                        .iter()
                        .find(|version| req.matches(version) && range.matches(version));

                    assert_eq!(
                        range.matches_req(&req),
                        shared.is_some(),
                        "range {range_input:?} against requirement {req_input:?}, shared version {:?}",
                        shared.map(|version| version.to_string()),
                    );
                }
            }
        }
    }

    mod matches_range {
        use super::*;

        fn req(input: &str) -> Requirement {
            Requirement::parse(input).unwrap()
        }

        fn range(input: &str) -> Range {
            Range::parse(input).unwrap()
        }

        #[test]
        fn matches_wildcard() {
            assert!(range("").matches_range(&range("")));
            assert!(range("").matches_range(&range("^1 || ^3")));
            assert!(range("^1 || ^3").matches_range(&range("*")));

            // Except pre-releases
            assert!(!range("").matches_range(&range("=1.2.3-alpha")));
        }

        #[test]
        fn matches_overlaps() {
            assert!(range(">=1.5 <2").matches_range(&range("^1.2 || ^3")));
            assert!(range("^1 || ^3").matches_range(&range("~3.2")));
            assert!(range("1.2.3 - 2.3.4").matches_range(&range(">=2.3.4")));

            assert!(!range("^1").matches_range(&range("^2 || ^3")));
            assert!(!range("1.2.3 - 2.3.4").matches_range(&range(">2.3.4 || <1.2.3")));
        }

        #[test]
        fn requires_one_version_for_a_clause() {
            let own = range(">=1.0.0 <=1.2.3");
            let other = range(">=1.2.3 !=1.2.3");

            // Each requirement overlaps on its own, but no version satisfies all of them
            assert!(own.matches_req(&req(">=1.2.3")));
            assert!(own.matches_req(&req("!=1.2.3")));
            assert!(!own.matches_range(&other));
            assert!(!other.matches_range(&own));

            assert!(!range("<2").matches_range(&range(">=1.9 !=1.9 !=1")));
            assert!(range("<2").matches_range(&range(">=1.9 !=1.9.0")));
        }

        #[test]
        fn matches_prereleases() {
            assert!(range(">=1.2.3-alpha <1.2.3").matches_range(&range("=1.2.3-beta || ^2")));

            // Both sides must opt into pre-releases
            assert!(!range("^1").matches_range(&range("=1.2.3-alpha")));
            assert!(!range(">=1.2.3-alpha").matches_range(&range(">=1.2.4-alpha <1.2.4")));
        }

        #[test]
        fn matches_scopes() {
            assert!(range(">=node-1").matches_range(&range("^1 || ^2")));
            assert!(!range(">=node-1").matches_range(&range("bun-1 || bun-2")));
        }

        #[test]
        fn matches_like_requirements() {
            for range_input in [">=1.2 <1.3 || >=3", "!=1.2.3", "", "1.2.3-alpha - 2.0.0"] {
                let range = range(range_input);

                for req_input in ["1.2", "!=1.2.3", "=1.2.3-alpha", "~2"] {
                    let req = req(req_input);
                    let expected = range.matches_req(&req);
                    let only = Range {
                        clauses: vec![Clause::Only(req.clone())],
                    };

                    assert_eq!(
                        range.matches_range(&only),
                        expected,
                        "{range_input:?} {req_input:?}"
                    );
                    assert_eq!(
                        req.matches_range(&range),
                        expected,
                        "{range_input:?} {req_input:?}"
                    );
                }
            }
        }

        // Verify against a brute force search for a shared version, in which
        // the grid includes every version that a match may be found on
        #[test]
        fn matches_same_as_shared_versions() {
            let ranges = [
                "",
                "*",
                "1.2",
                "=1.2.3",
                ">1.2",
                ">1.2.3",
                ">=1.2",
                "<2",
                "<1.2.3",
                "<=1.2",
                "~1.2.3",
                "^0.2.3",
                "^0.0.3",
                "^1.2",
                ">=1.2.3-alpha",
                "=1.2.3-beta",
                "<=1.2.3-alpha",
                ">1.2.3-alpha <1.2.3",
                ">1.2.2 <1.2.3-alpha",
                ">=1.2.3-beta <=1.2.3",
                ">=1.2 <1.3 || >=3",
                ">1.2.3 <1.2.4",
                "1.0.0 - 1.2.3",
                "1.2.3-alpha - 2.0.0",
                "1.2.3 - 2.3.1-beta",
                "=1.2.3-alpha || =2.3.1-alpha",
                ">=node-1",
                ">=node-1 <bun-2",
                "node-1.2.3 - node-2.3.1",
                "node-1.2.3 - 2.0.0",
                "bun-1",
                "!=1.2.3",
                "!=1.2",
                "!=0",
                ">=1.2 !=1.2.0 !=1.2.1",
                ">=1.2.3 !=1.2.3 <1.2.4",
                ">=1.2.3 !=1.2.3",
                ">=1.2.3-alpha !=1.2.3-alpha",
                "!=1.2.3-beta",
                ">=node-1 !=node-1.2",
                "=1.2.3.1",
                ">1.2.3.1",
                ">=1.2.3.1 <1.2.4",
                "!=1.2.3.1",
                "~1.2.3.1",
                "^0.0.3.1",
                "^0.0.0.1",
                "1.2.3.*",
                ">=1.2.3.1-alpha",
                "=1.2.3.0-beta",
                ">=1.2.3.1-alpha <1.2.3.1",
                "1.2.3.1 - 1.2.4.1",
                ">=1.2.3 !=1.2.3.0 <1.2.3.2",
            ];

            let mut versions = vec![];

            for scope in [None, Some("node"), Some("bun")] {
                for major in 0..=4 {
                    for minor in 0..=4 {
                        for patch in 0..=4 {
                            for revision in [None, Some(0), Some(1), Some(2)] {
                                for pre in [
                                    None,
                                    Some("0"),
                                    Some("alpha"),
                                    Some("alpha.0"),
                                    Some("beta"),
                                    Some("beta.0"),
                                ] {
                                    versions.push(Version {
                                        scope: scope.map(Into::into),
                                        revision,
                                        prerelease: pre.map(Into::into),
                                        ..Version::new(major, minor, patch)
                                    });
                                }
                            }
                        }
                    }
                }
            }

            let ranges = ranges.map(|input| (input, range(input)));

            for (lhs_input, lhs) in &ranges {
                for (rhs_input, rhs) in &ranges {
                    let shared = versions
                        .iter()
                        .find(|version| lhs.matches(version) && rhs.matches(version));

                    assert_eq!(
                        lhs.matches_range(rhs),
                        shared.is_some(),
                        "range {lhs_input:?} against range {rhs_input:?}, shared version {:?}",
                        shared.map(|version| version.to_string()),
                    );
                }
            }
        }
    }
}
