use proto_core::verify::{ProtoVerifyError, hash_reader};
use proto_core::{
    Id, LockRecord, ProtoConfig, ProtoEnvironment, ProtoLock, Tool, ToolContext, ToolSpec,
    flow::lock::{Locker, ProtoLockError},
    load_tool_from_locator,
};
use proto_pdk_api::{Checksum, ChecksumAlgorithm};
use starbase_sandbox::create_empty_sandbox;
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::Path;
use system_env::{SystemArch, SystemOS, SystemPlatform};
use version_spec::{UnresolvedVersionSpec, VersionSpec};

async fn create_tool_in_sandbox(sandbox_path: &Path) -> Tool {
    create_tool_in_sandbox_at(sandbox_path, sandbox_path).await
}

async fn create_tool_in_sandbox_at(sandbox_path: &Path, working_dir: &Path) -> Tool {
    create_tool_in_sandbox_with_env(sandbox_path, working_dir, None).await
}

async fn create_tool_in_sandbox_with_env(
    sandbox_path: &Path,
    working_dir: &Path,
    env_mode: Option<&str>,
) -> Tool {
    let mut proto = ProtoEnvironment::new_testing(sandbox_path).unwrap();
    proto.working_dir = working_dir.to_path_buf();
    proto.env_mode = env_mode.map(|env| env.to_owned());

    load_node_tool(proto).await
}

/// Create a tool as if running on the provided platform.
async fn create_tool_for_platform(sandbox_path: &Path, platform: SystemPlatform) -> Tool {
    let mut proto = ProtoEnvironment::new_testing(sandbox_path).unwrap();
    proto.working_dir = sandbox_path.to_path_buf();
    proto.set_host_platform(platform);

    load_node_tool(proto).await
}

async fn load_node_tool(proto: ProtoEnvironment) -> Tool {
    load_tool_from_locator(
        ToolContext::parse("node").unwrap(),
        proto,
        ProtoConfig::default()
            .builtin_plugins()
            .tools
            .get("node")
            .unwrap(),
    )
    .await
    .unwrap()
}

/// An operating system that proto has no builds for, so a record using it
/// can only have come from another machine.
fn other_os() -> SystemOS {
    SystemOS::Solaris
}

/// The platform that records are created with on the current machine.
fn host_platform() -> SystemPlatform {
    *ProtoEnvironment::default().get_host_platform()
}

fn make_record(version: &str, spec: &str, platform: Option<SystemPlatform>) -> LockRecord {
    let mut record = LockRecord {
        version: Some(VersionSpec::parse(version).unwrap()),
        spec: Some(UnresolvedVersionSpec::parse(spec).unwrap()),
        ..Default::default()
    };

    if let Some(platform) = platform {
        record.set_platform(&platform);
    }

    record
}

mod locker {
    use super::*;

    mod resolve_locked_record {
        use super::*;

        #[tokio::test(flavor = "multi_thread")]
        async fn returns_none_when_no_lockfile() {
            let sandbox = create_empty_sandbox();
            // No lockfile setting, so load_lock returns None
            sandbox.create_file(".prototools", "");

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let locker = Locker::new(&tool);

            let spec = ToolSpec::parse("20.0.0").unwrap();
            let result = locker.resolve_locked_record(&spec).unwrap();

            assert!(result.is_none());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn returns_matching_record() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "[settings]\nlockfile = true");

            // Pre-create a lockfile with a record
            let os = SystemOS::default();
            let arch = SystemArch::default();
            let mut lock = ProtoLock::default();
            lock.tools
                .entry(Id::raw("node"))
                .or_default()
                .push(LockRecord {
                    version: Some(VersionSpec::parse("20.0.0").unwrap()),
                    spec: Some(UnresolvedVersionSpec::parse("20.0.0").unwrap()),
                    os: Some(os),
                    arch: Some(arch),
                    ..Default::default()
                });
            lock.path = sandbox.path().join(".protolock");
            lock.save().unwrap();

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let locker = Locker::new(&tool);

            let spec = ToolSpec::parse("20.0.0").unwrap();
            let result = locker.resolve_locked_record(&spec).unwrap();

            assert!(result.is_some());
            let record = result.unwrap();
            assert_eq!(record.version, Some(VersionSpec::parse("20.0.0").unwrap()));
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn returns_none_when_no_matching_record() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "[settings]\nlockfile = true");

            // Create lockfile with a different version
            let mut lock = ProtoLock::default();
            lock.tools
                .entry(Id::raw("node"))
                .or_default()
                .push(LockRecord {
                    version: Some(VersionSpec::parse("18.0.0").unwrap()),
                    spec: Some(UnresolvedVersionSpec::parse("18.0.0").unwrap()),
                    os: Some(SystemOS::default()),
                    arch: Some(SystemArch::default()),
                    ..Default::default()
                });
            lock.path = sandbox.path().join(".protolock");
            lock.save().unwrap();

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let locker = Locker::new(&tool);

            let spec = ToolSpec::parse("20.0.0").unwrap();
            let result = locker.resolve_locked_record(&spec).unwrap();

            assert!(result.is_none());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn inherits_version_from_another_platform() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "[settings]\nlockfile = true");

            // The record was created on another platform, and includes data
            // that is only valid for that platform
            let mut record = make_record(
                "20.0.0",
                "^20",
                Some(SystemPlatform::new(other_os(), SystemArch::Sparc64)),
            );
            record.checksum = Some(Checksum::sha256("abcdef".into()));
            record.source = Some("https://example.com/node.tar.xz".into());
            record
                .metadata
                .insert("target".into(), "sparc64-solaris".into());

            let mut lock = ProtoLock::default();
            lock.tools.entry(Id::raw("node")).or_default().push(record);
            lock.path = sandbox.path().join(".protolock");
            lock.save().unwrap();

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let locker = Locker::new(&tool);

            let spec = ToolSpec::parse("^20").unwrap();
            let record = locker.resolve_locked_record(&spec).unwrap().unwrap();

            // The version applies to every platform
            assert_eq!(record.version, Some(VersionSpec::parse("20.0.0").unwrap()));

            // While the platform specific data does not
            assert_eq!(record.os, None);
            assert_eq!(record.arch, None);
            assert_eq!(record.checksum, None);
            assert_eq!(record.source, None);
            assert!(record.metadata.is_empty());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn errors_when_immutable_and_only_another_platform() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "[settings]\nlockfile = true");

            let mut record = make_record(
                "20.0.0",
                "^20",
                Some(SystemPlatform::new(other_os(), SystemArch::Sparc64)),
            );
            record.checksum = Some(Checksum::sha256("abcdef".into()));

            let mut lock = ProtoLock::default();
            lock.tools.entry(Id::raw("node")).or_default().push(record);
            lock.path = sandbox.path().join(".protolock");
            lock.save().unwrap();

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let locker = Locker::new(&tool);

            let mut spec = ToolSpec::parse("^20").unwrap();
            spec.immutable = true;

            // The other platform's checksum can't verify this platform's
            // download, so inheriting would silently skip verification
            assert!(matches!(
                locker.resolve_locked_record(&spec),
                Err(ProtoLockError::ImmutableMissingPlatformRecord { .. })
            ));
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn prefers_record_for_current_platform_when_immutable() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "[settings]\nlockfile = true");

            let mut lock = ProtoLock::default();
            lock.tools.entry(Id::raw("node")).or_default().extend([
                make_record(
                    "20.5.0",
                    "^20",
                    Some(SystemPlatform::new(other_os(), SystemArch::Sparc64)),
                ),
                make_record("20.0.0", "^20", Some(host_platform())),
            ]);
            lock.path = sandbox.path().join(".protolock");
            lock.save().unwrap();

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let locker = Locker::new(&tool);

            let mut spec = ToolSpec::parse("^20").unwrap();
            spec.immutable = true;

            let record = locker.resolve_locked_record(&spec).unwrap().unwrap();

            assert_eq!(record.version, Some(VersionSpec::parse("20.0.0").unwrap()));
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn prefers_record_for_current_platform() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "[settings]\nlockfile = true");

            let mut lock = ProtoLock::default();
            lock.tools.entry(Id::raw("node")).or_default().extend([
                make_record(
                    "20.5.0",
                    "^20",
                    Some(SystemPlatform::new(other_os(), SystemArch::Sparc64)),
                ),
                make_record("20.0.0", "^20", Some(host_platform())),
            ]);
            lock.path = sandbox.path().join(".protolock");
            lock.save().unwrap();

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let locker = Locker::new(&tool);

            let spec = ToolSpec::parse("^20").unwrap();
            let record = locker.resolve_locked_record(&spec).unwrap().unwrap();

            assert_eq!(record.version, Some(VersionSpec::parse("20.0.0").unwrap()));
            assert_eq!(record.os, Some(SystemOS::default()));
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn inherits_highest_version_when_platforms_differ() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "[settings]\nlockfile = true");

            // Two other platforms locked different versions for the same spec
            let mut lock = ProtoLock::default();
            lock.tools.entry(Id::raw("node")).or_default().extend([
                make_record(
                    "20.5.0",
                    "^20",
                    Some(SystemPlatform::new(other_os(), SystemArch::Sparc64)),
                ),
                make_record(
                    "20.9.0",
                    "^20",
                    Some(SystemPlatform::new(other_os(), SystemArch::Mips64)),
                ),
            ]);
            lock.path = sandbox.path().join(".protolock");
            lock.save().unwrap();

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let locker = Locker::new(&tool);

            let spec = ToolSpec::parse("^20").unwrap();
            let record = locker.resolve_locked_record(&spec).unwrap().unwrap();

            assert_eq!(record.version, Some(VersionSpec::parse("20.9.0").unwrap()));
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn doesnt_inherit_from_another_spec() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "[settings]\nlockfile = true");

            let mut lock = ProtoLock::default();
            lock.tools
                .entry(Id::raw("node"))
                .or_default()
                .push(make_record(
                    "18.0.0",
                    "^18",
                    Some(SystemPlatform::new(other_os(), SystemArch::Sparc64)),
                ));
            lock.path = sandbox.path().join(".protolock");
            lock.save().unwrap();

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let locker = Locker::new(&tool);

            let spec = ToolSpec::parse("^20").unwrap();

            assert!(locker.resolve_locked_record(&spec).unwrap().is_none());
        }
    }

    mod insert_record {
        use super::*;

        #[tokio::test(flavor = "multi_thread")]
        async fn inserts_new_record() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "[settings]\nlockfile = true");

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let locker = Locker::new(&tool);

            let record = make_record("20.0.0", "20.0.0", Some(host_platform()));

            locker.insert_record_into_lockfile(&record).unwrap();

            // Verify it was persisted
            let lock = ProtoLock::load_from(sandbox.path()).unwrap();
            let records = lock.tools.get(&Id::raw("node")).unwrap();
            assert_eq!(records.len(), 1);
            assert_eq!(
                records[0].version,
                Some(VersionSpec::parse("20.0.0").unwrap())
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn replaces_record_with_higher_version() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "[settings]\nlockfile = true");

            // Pre-create lockfile with v20.0.0
            let os = SystemOS::default();
            let arch = SystemArch::default();
            let mut lock = ProtoLock::default();
            lock.tools
                .entry(Id::raw("node"))
                .or_default()
                .push(LockRecord {
                    version: Some(VersionSpec::parse("20.0.0").unwrap()),
                    spec: Some(UnresolvedVersionSpec::parse("20.0.0").unwrap()),
                    os: Some(os),
                    arch: Some(arch),
                    ..Default::default()
                });
            lock.path = sandbox.path().join(".protolock");
            lock.save().unwrap();

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let locker = Locker::new(&tool);

            // Insert higher version with same spec
            let record = make_record("20.1.0", "20.0.0", Some(host_platform()));
            locker.insert_record_into_lockfile(&record).unwrap();

            // Should have replaced (still 1 record)
            let lock = ProtoLock::load_from(sandbox.path()).unwrap();
            let records = lock.tools.get(&Id::raw("node")).unwrap();
            assert_eq!(records.len(), 1);
            assert_eq!(
                records[0].version,
                Some(VersionSpec::parse("20.1.0").unwrap())
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn no_op_when_no_lockfile_config() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "");

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let locker = Locker::new(&tool);

            let record = make_record("20.0.0", "20.0.0", Some(host_platform()));

            // Should not error, just no-op
            locker.insert_record_into_lockfile(&record).unwrap();

            // No lockfile should exist
            assert!(!sandbox.path().join(".protolock").exists());
        }
    }

    mod update_spec {
        use super::*;

        #[tokio::test(flavor = "multi_thread")]
        async fn updates_matching_records_across_os_arch() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "[settings]\nlockfile = true");

            // Pre-create a lockfile with records across multiple platforms
            let mut linux_record = make_record(
                "20.0.0",
                "^20",
                Some(SystemPlatform::new(SystemOS::Linux, SystemArch::X64)),
            );
            linux_record.checksum = Some(Checksum::sha256("linux_hash".into()));

            let mut macos_record = make_record(
                "20.0.0",
                "^20",
                Some(SystemPlatform::new(SystemOS::MacOS, SystemArch::Arm64)),
            );
            macos_record.checksum = Some(Checksum::sha256("macos_hash".into()));

            let other_record = make_record(
                "18.0.0",
                "18.0.0",
                Some(SystemPlatform::new(SystemOS::Linux, SystemArch::X64)),
            );

            let mut lock = ProtoLock::default();
            lock.tools.insert(
                Id::raw("node"),
                vec![linux_record, macos_record, other_record],
            );
            lock.path = sandbox.path().join(".protolock");
            lock.save().unwrap();

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let locker = Locker::new(&tool);

            locker
                .update_spec_in_lockfile(
                    &UnresolvedVersionSpec::parse("^20").unwrap(),
                    &UnresolvedVersionSpec::parse("21.1.0").unwrap(),
                    &VersionSpec::parse("21.1.0").unwrap(),
                )
                .unwrap();

            let lock = ProtoLock::load_from(sandbox.path()).unwrap();
            let records = lock.tools.get(&Id::raw("node")).unwrap();

            assert_eq!(records.len(), 3);

            let migrated = records
                .iter()
                .filter(|record| {
                    record.spec == Some(UnresolvedVersionSpec::parse("21.1.0").unwrap())
                })
                .collect::<Vec<_>>();

            assert_eq!(migrated.len(), 2);

            for record in migrated {
                assert_eq!(record.version, Some(VersionSpec::parse("21.1.0").unwrap()));
                assert_eq!(record.checksum, None);
            }

            // Platforms are preserved
            assert!(
                records
                    .iter()
                    .any(|record| record.os == Some(SystemOS::Linux)
                        && record.arch == Some(SystemArch::X64)
                        && record.spec == Some(UnresolvedVersionSpec::parse("21.1.0").unwrap()))
            );
            assert!(
                records
                    .iter()
                    .any(|record| record.os == Some(SystemOS::MacOS)
                        && record.arch == Some(SystemArch::Arm64))
            );

            // Other specs are left untouched
            let other = records
                .iter()
                .find(|record| record.spec == Some(UnresolvedVersionSpec::parse("18.0.0").unwrap()))
                .unwrap();

            assert_eq!(other.version, Some(VersionSpec::parse("18.0.0").unwrap()));
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn keeps_records_without_checksums_for_other_platforms() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "[settings]\nlockfile = true");

            let linux = SystemPlatform::new(SystemOS::Linux, SystemArch::X64);
            let macos = SystemPlatform::new(SystemOS::MacOS, SystemArch::Arm64);

            let mut lock = ProtoLock::default();

            for platform in [linux, macos] {
                let mut record = make_record("20.0.0", "^20", Some(platform));
                record.checksum = Some(Checksum::sha256(format!("{platform}_hash")));

                lock.tools.entry(Id::raw("node")).or_default().push(record);
            }

            lock.path = sandbox.path().join(".protolock");
            lock.save().unwrap();

            // Repin on macOS
            let tool = create_tool_for_platform(sandbox.path(), macos).await;

            Locker::new(&tool)
                .update_spec_in_lockfile(
                    &UnresolvedVersionSpec::parse("^20").unwrap(),
                    &UnresolvedVersionSpec::parse("21.1.0").unwrap(),
                    &VersionSpec::parse("21.1.0").unwrap(),
                )
                .unwrap();

            // The platforms are still locked, so that `proto lock` records
            // their checksums for the new version
            assert_eq!(
                Locker::new(&tool).get_locked_platforms().unwrap(),
                BTreeSet::from([linux, macos])
            );

            // While an immutable install on Linux resolves the new version,
            // but can't verify its download
            let tool = create_tool_for_platform(sandbox.path(), linux).await;
            let locker = Locker::new(&tool);

            let mut spec = ToolSpec::parse("21.1.0").unwrap();
            spec.immutable = true;
            spec.version_locked = locker.resolve_locked_record(&spec).unwrap();

            assert_eq!(
                spec.version_locked.as_ref().unwrap().version,
                Some(VersionSpec::parse("21.1.0").unwrap())
            );

            let mut install_record = make_record("21.1.0", "21.1.0", Some(linux));
            install_record.checksum = Some(Checksum::sha256("linux_hash_21".into()));

            assert!(matches!(
                locker.verify_locked_record(&spec, &install_record),
                Err(ProtoLockError::ImmutableMissingChecksum { .. })
            ));
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn keeps_existing_record_matching_new_spec() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "[settings]\nlockfile = true");

            let old_record = make_record("20.0.0", "^20", Some(host_platform()));

            // An ad-hoc install already exists for the new spec, with a checksum
            let mut new_record = make_record("21.1.0", "21.1.0", Some(host_platform()));
            new_record.checksum = Some(Checksum::sha256("real_hash".into()));

            let mut lock = ProtoLock::default();
            lock.tools
                .insert(Id::raw("node"), vec![old_record, new_record]);
            lock.path = sandbox.path().join(".protolock");
            lock.save().unwrap();

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let locker = Locker::new(&tool);

            locker
                .update_spec_in_lockfile(
                    &UnresolvedVersionSpec::parse("^20").unwrap(),
                    &UnresolvedVersionSpec::parse("21.1.0").unwrap(),
                    &VersionSpec::parse("21.1.0").unwrap(),
                )
                .unwrap();

            let lock = ProtoLock::load_from(sandbox.path()).unwrap();
            let records = lock.tools.get(&Id::raw("node")).unwrap();

            // The migrated record was merged into the existing one
            assert_eq!(records.len(), 1);
            assert_eq!(
                records[0].spec,
                Some(UnresolvedVersionSpec::parse("21.1.0").unwrap())
            );
            assert_eq!(
                records[0].checksum,
                Some(Checksum::sha256("real_hash".into()))
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn keeps_checksum_when_version_unchanged() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "[settings]\nlockfile = true");

            let mut record = make_record("20.0.0", "^20", Some(host_platform()));
            record.checksum = Some(Checksum::sha256("keep_me".into()));

            let mut lock = ProtoLock::default();
            lock.tools.insert(Id::raw("node"), vec![record]);
            lock.path = sandbox.path().join(".protolock");
            lock.save().unwrap();

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let locker = Locker::new(&tool);

            // Same version, different spec
            locker
                .update_spec_in_lockfile(
                    &UnresolvedVersionSpec::parse("^20").unwrap(),
                    &UnresolvedVersionSpec::parse("20.0.0").unwrap(),
                    &VersionSpec::parse("20.0.0").unwrap(),
                )
                .unwrap();

            let lock = ProtoLock::load_from(sandbox.path()).unwrap();
            let records = lock.tools.get(&Id::raw("node")).unwrap();

            assert_eq!(records.len(), 1);
            assert_eq!(
                records[0].spec,
                Some(UnresolvedVersionSpec::parse("20.0.0").unwrap())
            );
            assert_eq!(
                records[0].checksum,
                Some(Checksum::sha256("keep_me".into()))
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn no_op_when_spec_not_found() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "[settings]\nlockfile = true");

            let record = make_record("18.0.0", "18.0.0", Some(host_platform()));

            let mut lock = ProtoLock::default();
            lock.tools.insert(Id::raw("node"), vec![record]);
            lock.path = sandbox.path().join(".protolock");
            lock.save().unwrap();

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let locker = Locker::new(&tool);

            locker
                .update_spec_in_lockfile(
                    &UnresolvedVersionSpec::parse("^20").unwrap(),
                    &UnresolvedVersionSpec::parse("21.1.0").unwrap(),
                    &VersionSpec::parse("21.1.0").unwrap(),
                )
                .unwrap();

            let lock = ProtoLock::load_from(sandbox.path()).unwrap();
            let records = lock.tools.get(&Id::raw("node")).unwrap();

            assert_eq!(records.len(), 1);
            assert_eq!(
                records[0].spec,
                Some(UnresolvedVersionSpec::parse("18.0.0").unwrap())
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn no_op_when_specs_are_equal() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "[settings]\nlockfile = true");

            let mut record = make_record("20.0.0", "20.0.0", Some(host_platform()));
            record.checksum = Some(Checksum::sha256("keep_me".into()));

            let mut lock = ProtoLock::default();
            lock.tools.insert(Id::raw("node"), vec![record]);
            lock.path = sandbox.path().join(".protolock");
            lock.save().unwrap();

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let locker = Locker::new(&tool);

            locker
                .update_spec_in_lockfile(
                    &UnresolvedVersionSpec::parse("20.0.0").unwrap(),
                    &UnresolvedVersionSpec::parse("20.0.0").unwrap(),
                    &VersionSpec::parse("20.0.0").unwrap(),
                )
                .unwrap();

            // The checksum should not have been wiped
            let lock = ProtoLock::load_from(sandbox.path()).unwrap();
            let records = lock.tools.get(&Id::raw("node")).unwrap();

            assert_eq!(records.len(), 1);
            assert_eq!(
                records[0].checksum,
                Some(Checksum::sha256("keep_me".into()))
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn no_op_when_no_lockfile_config() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "");

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let locker = Locker::new(&tool);

            locker
                .update_spec_in_lockfile(
                    &UnresolvedVersionSpec::parse("^20").unwrap(),
                    &UnresolvedVersionSpec::parse("21.1.0").unwrap(),
                    &VersionSpec::parse("21.1.0").unwrap(),
                )
                .unwrap();

            assert!(!sandbox.path().join(".protolock").exists());
        }
    }

    mod remove_spec {
        use super::*;

        #[tokio::test(flavor = "multi_thread")]
        async fn removes_matching_records_across_os_arch() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "[settings]\nlockfile = true");

            let mut lock = ProtoLock::default();
            lock.tools.insert(
                Id::raw("node"),
                vec![
                    make_record(
                        "20.0.0",
                        "^20",
                        Some(SystemPlatform::new(SystemOS::Linux, SystemArch::X64)),
                    ),
                    make_record(
                        "20.0.0",
                        "^20",
                        Some(SystemPlatform::new(SystemOS::MacOS, SystemArch::Arm64)),
                    ),
                    make_record(
                        "18.0.0",
                        "18.0.0",
                        Some(SystemPlatform::new(SystemOS::Linux, SystemArch::X64)),
                    ),
                ],
            );
            lock.path = sandbox.path().join(".protolock");
            lock.save().unwrap();

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let locker = Locker::new(&tool);

            locker
                .remove_spec_from_lockfile(&UnresolvedVersionSpec::parse("^20").unwrap())
                .unwrap();

            let lock = ProtoLock::load_from(sandbox.path()).unwrap();
            let records = lock.tools.get(&Id::raw("node")).unwrap();

            assert_eq!(records.len(), 1);
            assert_eq!(
                records[0].spec,
                Some(UnresolvedVersionSpec::parse("18.0.0").unwrap())
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn removes_tool_entry_when_all_records_removed() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "[settings]\nlockfile = true");

            let mut lock = ProtoLock::default();
            lock.tools.insert(
                Id::raw("node"),
                vec![make_record("20.0.0", "^20", Some(host_platform()))],
            );
            lock.tools.insert(
                Id::raw("bun"),
                vec![make_record("1.0.0", "1.0.0", Some(host_platform()))],
            );
            lock.path = sandbox.path().join(".protolock");
            lock.save().unwrap();

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let locker = Locker::new(&tool);

            locker
                .remove_spec_from_lockfile(&UnresolvedVersionSpec::parse("^20").unwrap())
                .unwrap();

            let lock = ProtoLock::load_from(sandbox.path()).unwrap();

            assert!(!lock.tools.contains_key(&Id::raw("node")));
            assert!(lock.tools.contains_key(&Id::raw("bun")));
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn no_op_when_spec_not_found() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "[settings]\nlockfile = true");

            let mut lock = ProtoLock::default();
            lock.tools.insert(
                Id::raw("node"),
                vec![make_record("18.0.0", "18.0.0", Some(host_platform()))],
            );
            lock.path = sandbox.path().join(".protolock");
            lock.save().unwrap();

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let locker = Locker::new(&tool);

            locker
                .remove_spec_from_lockfile(&UnresolvedVersionSpec::parse("^20").unwrap())
                .unwrap();

            let lock = ProtoLock::load_from(sandbox.path()).unwrap();
            let records = lock.tools.get(&Id::raw("node")).unwrap();

            assert_eq!(records.len(), 1);
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn no_op_when_no_lockfile_config() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "");

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let locker = Locker::new(&tool);

            locker
                .remove_spec_from_lockfile(&UnresolvedVersionSpec::parse("^20").unwrap())
                .unwrap();

            assert!(!sandbox.path().join(".protolock").exists());
        }
    }

    mod get_locked_versions {
        use super::*;

        #[tokio::test(flavor = "multi_thread")]
        async fn returns_versions_for_every_os_arch() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "[settings]\nlockfile = true");

            let other_os = if SystemOS::default() == SystemOS::Linux {
                SystemOS::MacOS
            } else {
                SystemOS::Linux
            };

            let mut lock = ProtoLock::default();
            lock.tools.insert(
                Id::raw("node"),
                vec![
                    // Current platform
                    make_record("20.0.0", "^20", Some(host_platform())),
                    // Other platform
                    make_record(
                        "21.0.0",
                        "^21",
                        Some(SystemPlatform::new(other_os, SystemArch::default())),
                    ),
                    // Backwards compatible record without os/arch
                    make_record("18.0.0", "18.0.0", None),
                ],
            );
            lock.path = sandbox.path().join(".protolock");
            lock.save().unwrap();

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let locker = Locker::new(&tool);

            let versions = locker.get_locked_versions().unwrap();

            // A version locked by another platform is inherited when this
            // platform has no record of its own, so it counts as locked
            assert_eq!(versions.len(), 3);
            assert!(versions.contains(&VersionSpec::parse("18.0.0").unwrap()));
            assert!(versions.contains(&VersionSpec::parse("20.0.0").unwrap()));
            assert!(versions.contains(&VersionSpec::parse("21.0.0").unwrap()));
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn returns_empty_when_no_lockfile() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "");

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let locker = Locker::new(&tool);

            let versions = locker.get_locked_versions().unwrap();

            assert!(versions.is_empty());
        }
    }

    mod config_scoping {
        use super::*;

        #[tokio::test(flavor = "multi_thread")]
        async fn ignores_lock_when_tool_pinned_in_unlocked_nested_config() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "[settings]\nlockfile = true");
            sandbox.create_file("nested/.prototools", "node = \"20.0.0\"");

            // Pre-create a lockfile in the locked root with a matching record
            let os = SystemOS::default();
            let arch = SystemArch::default();
            let mut lock = ProtoLock::default();
            lock.tools
                .entry(Id::raw("node"))
                .or_default()
                .push(LockRecord {
                    version: Some(VersionSpec::parse("20.0.0").unwrap()),
                    spec: Some(UnresolvedVersionSpec::parse("20.0.0").unwrap()),
                    os: Some(os),
                    arch: Some(arch),
                    ..Default::default()
                });
            lock.path = sandbox.path().join(".protolock");
            lock.save().unwrap();

            let tool =
                create_tool_in_sandbox_at(sandbox.path(), &sandbox.path().join("nested")).await;
            let locker = Locker::new(&tool);

            // The nested config defines node, so the parent lock doesn't apply
            let spec = ToolSpec::parse("20.0.0").unwrap();
            let result = locker.resolve_locked_record(&spec).unwrap();

            assert!(result.is_none());

            // And inserting a record is a no-op
            let record = make_record("21.0.0", "21.0.0", Some(host_platform()));
            locker.insert_record_into_lockfile(&record).unwrap();

            let lock = ProtoLock::load_from(sandbox.path()).unwrap();
            let records = lock.tools.get(&Id::raw("node")).unwrap();

            assert_eq!(records.len(), 1);
            assert_eq!(
                records[0].version,
                Some(VersionSpec::parse("20.0.0").unwrap())
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn routes_to_the_config_that_pins_the_tool() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".prototools",
                "node = \"20.0.0\"\n\n[settings]\nlockfile = true",
            );
            sandbox.create_file("nested/.prototools", "bun = \"1.0.0\"");

            let tool =
                create_tool_in_sandbox_at(sandbox.path(), &sandbox.path().join("nested")).await;
            let locker = Locker::new(&tool);

            // Node is pinned in the locked root, so records are written there,
            // even when running from within the nested config's directory
            let record = make_record("20.0.0", "20.0.0", Some(host_platform()));

            locker.insert_record_into_lockfile(&record).unwrap();

            assert!(!sandbox.path().join("nested/.protolock").exists());

            let lock = ProtoLock::load_from(sandbox.path()).unwrap();
            let records = lock.tools.get(&Id::raw("node")).unwrap();

            assert_eq!(records.len(), 1);
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn ignores_lock_for_adhoc_tool_when_closest_config_is_unlocked() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "[settings]\nlockfile = true");
            sandbox.create_file("nested/.prototools", "bun = \"1.0.0\"");

            let tool =
                create_tool_in_sandbox_at(sandbox.path(), &sandbox.path().join("nested")).await;
            let locker = Locker::new(&tool);

            // Node isn't pinned anywhere, so it's owned by the closest
            // config (nested), which isn't locked
            let record = make_record("20.0.0", "20.0.0", Some(host_platform()));

            locker.insert_record_into_lockfile(&record).unwrap();

            assert!(!sandbox.path().join(".protolock").exists());
            assert!(!sandbox.path().join("nested/.protolock").exists());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn applies_lock_for_adhoc_tool_within_locked_config_scope() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "[settings]\nlockfile = true");

            // No configs between the locked root and the working directory
            let tool =
                create_tool_in_sandbox_at(sandbox.path(), &sandbox.path().join("nested/deep"))
                    .await;
            let locker = Locker::new(&tool);

            let record = make_record("20.0.0", "20.0.0", Some(host_platform()));

            locker.insert_record_into_lockfile(&record).unwrap();

            let lock = ProtoLock::load_from(sandbox.path()).unwrap();

            assert!(lock.tools.contains_key(&Id::raw("node")));
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn supports_sibling_lockfiles_in_nested_configs() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".prototools",
                "node = \"20.0.0\"\n\n[settings]\nlockfile = true",
            );
            sandbox.create_file(
                "nested/.prototools",
                "node = \"22.0.0\"\n\n[settings]\nlockfile = true",
            );

            let tool =
                create_tool_in_sandbox_at(sandbox.path(), &sandbox.path().join("nested")).await;
            let locker = Locker::new(&tool);

            // The nested config defines node and is locked itself,
            // so records are written to its own lockfile
            let record = make_record("22.0.0", "22.0.0", Some(host_platform()));

            locker.insert_record_into_lockfile(&record).unwrap();

            assert!(!sandbox.path().join(".protolock").exists());

            let lock = ProtoLock::load_from(sandbox.path().join("nested")).unwrap();
            let records = lock.tools.get(&Id::raw("node")).unwrap();

            assert_eq!(records.len(), 1);
            assert_eq!(
                records[0].version,
                Some(VersionSpec::parse("22.0.0").unwrap())
            );
        }
    }

    mod env_scoping {
        use super::*;

        fn create_lock(path: &Path, version: &str) {
            let mut lock = ProtoLock::default();
            lock.tools
                .entry(Id::raw("node"))
                .or_default()
                .push(make_record(version, version, Some(host_platform())));
            lock.path = path.to_path_buf();
            lock.save().unwrap();
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn routes_to_the_env_lockfile_when_pinned_in_env_config() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".prototools",
                "node = \"20.0.0\"\n\n[settings]\nlockfile = true",
            );
            sandbox.create_file(".prototools.production", "node = \"22.0.0\"");

            create_lock(&sandbox.path().join(".protolock"), "20.0.0");
            create_lock(&sandbox.path().join(".protolock.production"), "22.0.0");

            let tool =
                create_tool_in_sandbox_with_env(sandbox.path(), sandbox.path(), Some("production"))
                    .await;
            let locker = Locker::new(&tool);

            // Resolves from the env lockfile, and never the base lockfile
            let record = locker
                .resolve_locked_record(&ToolSpec::parse("22.0.0").unwrap())
                .unwrap()
                .unwrap();

            assert_eq!(record.version, Some(VersionSpec::parse("22.0.0").unwrap()));

            assert!(
                locker
                    .resolve_locked_record(&ToolSpec::parse("20.0.0").unwrap())
                    .unwrap()
                    .is_none()
            );

            // Records are written to the env lockfile
            let record = make_record("22.1.0", "22.1.0", Some(host_platform()));

            locker.insert_record_into_lockfile(&record).unwrap();

            let env_lock = ProtoLock::load(sandbox.path().join(".protolock.production")).unwrap();
            let records = env_lock.tools.get(&Id::raw("node")).unwrap();

            assert_eq!(records.len(), 2);
            assert_eq!(
                records[1].version,
                Some(VersionSpec::parse("22.1.0").unwrap())
            );

            // While the base lockfile is untouched
            let base_lock = ProtoLock::load_from(sandbox.path()).unwrap();
            let records = base_lock.tools.get(&Id::raw("node")).unwrap();

            assert_eq!(records.len(), 1);
            assert_eq!(
                records[0].version,
                Some(VersionSpec::parse("20.0.0").unwrap())
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn routes_to_the_base_lockfile_when_not_pinned_in_env_config() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".prototools",
                "node = \"20.0.0\"\n\n[settings]\nlockfile = true",
            );
            sandbox.create_file(".prototools.production", "bun = \"1.0.0\"");

            create_lock(&sandbox.path().join(".protolock"), "20.0.0");

            let tool =
                create_tool_in_sandbox_with_env(sandbox.path(), sandbox.path(), Some("production"))
                    .await;
            let locker = Locker::new(&tool);

            let record = locker
                .resolve_locked_record(&ToolSpec::parse("20.0.0").unwrap())
                .unwrap()
                .unwrap();

            assert_eq!(record.version, Some(VersionSpec::parse("20.0.0").unwrap()));

            let record = make_record("20.1.0", "20.1.0", Some(host_platform()));

            locker.insert_record_into_lockfile(&record).unwrap();

            let base_lock = ProtoLock::load_from(sandbox.path()).unwrap();

            assert_eq!(base_lock.tools.get(&Id::raw("node")).unwrap().len(), 2);

            // The env config doesn't define node, so its lockfile is never created
            assert!(!sandbox.path().join(".protolock.production").exists());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn ignores_env_lockfile_when_env_not_active() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".prototools",
                "node = \"20.0.0\"\n\n[settings]\nlockfile = true",
            );
            sandbox.create_file(".prototools.production", "node = \"22.0.0\"");

            create_lock(&sandbox.path().join(".protolock.production"), "22.0.0");

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let locker = Locker::new(&tool);

            assert!(
                locker
                    .resolve_locked_record(&ToolSpec::parse("22.0.0").unwrap())
                    .unwrap()
                    .is_none()
            );

            let record = make_record("20.0.0", "20.0.0", Some(host_platform()));

            locker.insert_record_into_lockfile(&record).unwrap();

            let base_lock = ProtoLock::load_from(sandbox.path()).unwrap();

            assert!(base_lock.tools.contains_key(&Id::raw("node")));

            // Inactive env lockfiles are never touched
            let env_lock = ProtoLock::load(sandbox.path().join(".protolock.production")).unwrap();
            let records = env_lock.tools.get(&Id::raw("node")).unwrap();

            assert_eq!(records.len(), 1);
            assert_eq!(
                records[0].version,
                Some(VersionSpec::parse("22.0.0").unwrap())
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn removes_from_the_env_lockfile_only() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".prototools",
                "node = \"20.0.0\"\n\n[settings]\nlockfile = true",
            );
            sandbox.create_file(".prototools.production", "node = \"22.0.0\"");

            create_lock(&sandbox.path().join(".protolock"), "20.0.0");
            create_lock(&sandbox.path().join(".protolock.production"), "22.0.0");

            let tool =
                create_tool_in_sandbox_with_env(sandbox.path(), sandbox.path(), Some("production"))
                    .await;

            Locker::new(&tool).remove_from_lockfile().unwrap();

            // Empty lockfiles are removed
            assert!(!sandbox.path().join(".protolock.production").exists());

            let base_lock = ProtoLock::load_from(sandbox.path()).unwrap();

            assert!(base_lock.tools.contains_key(&Id::raw("node")));
        }
    }

    mod remove_version {
        use super::*;

        #[tokio::test(flavor = "multi_thread")]
        async fn removes_matching_version() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "[settings]\nlockfile = true");

            // Create lockfile with two records
            let os = SystemOS::default();
            let arch = SystemArch::default();
            let mut lock = ProtoLock::default();
            let records = lock.tools.entry(Id::raw("node")).or_default();
            records.push(LockRecord {
                version: Some(VersionSpec::parse("18.0.0").unwrap()),
                spec: Some(UnresolvedVersionSpec::parse("18.0.0").unwrap()),
                os: Some(os),
                arch: Some(arch),
                ..Default::default()
            });
            records.push(LockRecord {
                version: Some(VersionSpec::parse("20.0.0").unwrap()),
                spec: Some(UnresolvedVersionSpec::parse("20.0.0").unwrap()),
                os: Some(os),
                arch: Some(arch),
                ..Default::default()
            });
            lock.path = sandbox.path().join(".protolock");
            lock.save().unwrap();

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let locker = Locker::new(&tool);

            locker
                .remove_version_from_lockfile(&VersionSpec::parse("18.0.0").unwrap())
                .unwrap();

            // Only v20 should remain
            let lock = ProtoLock::load_from(sandbox.path()).unwrap();
            let records = lock.tools.get(&Id::raw("node")).unwrap();
            assert_eq!(records.len(), 1);
            assert_eq!(
                records[0].version,
                Some(VersionSpec::parse("20.0.0").unwrap())
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn removes_tool_entry_when_last_version() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "[settings]\nlockfile = true");

            let os = SystemOS::default();
            let arch = SystemArch::default();
            let mut lock = ProtoLock::default();
            lock.tools
                .entry(Id::raw("node"))
                .or_default()
                .push(LockRecord {
                    version: Some(VersionSpec::parse("20.0.0").unwrap()),
                    spec: Some(UnresolvedVersionSpec::parse("20.0.0").unwrap()),
                    os: Some(os),
                    arch: Some(arch),
                    ..Default::default()
                });
            lock.path = sandbox.path().join(".protolock");
            lock.save().unwrap();

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let locker = Locker::new(&tool);

            locker
                .remove_version_from_lockfile(&VersionSpec::parse("20.0.0").unwrap())
                .unwrap();

            // Tool entry should be gone, and lockfile deleted since empty
            assert!(!sandbox.path().join(".protolock").exists());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn no_op_when_version_not_found() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "[settings]\nlockfile = true");

            let os = SystemOS::default();
            let arch = SystemArch::default();
            let mut lock = ProtoLock::default();
            lock.tools
                .entry(Id::raw("node"))
                .or_default()
                .push(LockRecord {
                    version: Some(VersionSpec::parse("20.0.0").unwrap()),
                    spec: Some(UnresolvedVersionSpec::parse("20.0.0").unwrap()),
                    os: Some(os),
                    arch: Some(arch),
                    ..Default::default()
                });
            lock.path = sandbox.path().join(".protolock");
            lock.save().unwrap();

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let locker = Locker::new(&tool);

            // Remove a version that doesn't exist
            locker
                .remove_version_from_lockfile(&VersionSpec::parse("16.0.0").unwrap())
                .unwrap();

            // Original record still exists
            let lock = ProtoLock::load_from(sandbox.path()).unwrap();
            let records = lock.tools.get(&Id::raw("node")).unwrap();
            assert_eq!(records.len(), 1);
        }
    }

    mod remove_from_lockfile {
        use super::*;

        #[tokio::test(flavor = "multi_thread")]
        async fn removes_entire_tool() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "[settings]\nlockfile = true");

            let os = SystemOS::default();
            let arch = SystemArch::default();
            let mut lock = ProtoLock::default();
            lock.tools
                .entry(Id::raw("node"))
                .or_default()
                .push(LockRecord {
                    version: Some(VersionSpec::parse("20.0.0").unwrap()),
                    spec: Some(UnresolvedVersionSpec::parse("20.0.0").unwrap()),
                    os: Some(os),
                    arch: Some(arch),
                    ..Default::default()
                });
            // Add another tool to keep the file around
            lock.tools
                .entry(Id::raw("bun"))
                .or_default()
                .push(LockRecord {
                    version: Some(VersionSpec::parse("1.0.0").unwrap()),
                    spec: Some(UnresolvedVersionSpec::parse("1.0.0").unwrap()),
                    ..Default::default()
                });
            lock.path = sandbox.path().join(".protolock");
            lock.save().unwrap();

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let locker = Locker::new(&tool);

            locker.remove_from_lockfile().unwrap();

            // Node should be gone, bun should remain
            let lock = ProtoLock::load_from(sandbox.path()).unwrap();
            assert!(!lock.tools.contains_key(&Id::raw("node")));
            assert!(lock.tools.contains_key(&Id::raw("bun")));
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn keeps_records_of_other_backends() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "[settings]\nlockfile = true");

            let mut asdf_record = make_record("20.0.0", "20", Some(host_platform()));
            asdf_record.backend = Some(Id::raw("asdf"));

            save_node_records(
                sandbox.path(),
                vec![
                    make_record("20.0.0", "20", Some(host_platform())),
                    make_record(
                        "20.0.0",
                        "20",
                        Some(SystemPlatform {
                            os: other_os(),
                            ..host_platform()
                        }),
                    ),
                    asdf_record.clone(),
                ],
            );

            let tool = create_tool_in_sandbox(sandbox.path()).await;

            Locker::new(&tool).remove_from_lockfile().unwrap();

            assert_eq!(load_node_records(sandbox.path()), [asdf_record]);
        }
    }

    fn save_node_records(sandbox_path: &Path, records: Vec<LockRecord>) {
        let mut lock = ProtoLock::default();
        lock.tools.insert(Id::raw("node"), records);
        lock.path = sandbox_path.join(".protolock");
        lock.save().unwrap();
    }

    fn load_node_records(sandbox_path: &Path) -> Vec<LockRecord> {
        ProtoLock::load_from(sandbox_path)
            .unwrap()
            .tools
            .get(&Id::raw("node"))
            .cloned()
            .unwrap_or_default()
    }

    /// A spec resolved to the provided version, from the lockfile (like an
    /// install), or not (like an install with `--update-lockfile`).
    fn resolved_spec(req: &str, version: &str, from_lockfile: bool) -> ToolSpec {
        let mut spec = ToolSpec::parse(req).unwrap();
        spec.resolve_from_lockfile = from_lockfile;
        spec.resolve(VersionSpec::parse(version).unwrap());
        spec
    }

    mod insert_install_record {
        use super::*;

        #[tokio::test(flavor = "multi_thread")]
        async fn keeps_record_with_higher_version() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "[settings]\nlockfile = true");

            save_node_records(
                sandbox.path(),
                vec![make_record("20.1.0", "20", Some(host_platform()))],
            );

            let tool = create_tool_in_sandbox(sandbox.path()).await;

            Locker::new(&tool)
                .insert_install_record(
                    &resolved_spec("20", "20.0.0", true),
                    &make_record("20.0.0", "20", Some(host_platform())),
                )
                .unwrap();

            let records = load_node_records(sandbox.path());

            assert_eq!(records.len(), 1);
            assert_eq!(
                records[0].version,
                Some(VersionSpec::parse("20.1.0").unwrap())
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn replaces_record_with_higher_version_when_updating() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "[settings]\nlockfile = true");

            let other_platform = make_record(
                "20.1.0",
                "20",
                Some(SystemPlatform {
                    os: other_os(),
                    ..host_platform()
                }),
            );

            save_node_records(
                sandbox.path(),
                vec![
                    make_record("20.1.0", "20", Some(host_platform())),
                    other_platform.clone(),
                ],
            );

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let mut record = make_record("20.0.0", "20", Some(host_platform()));
            record.checksum = Some(Checksum::sha256("abcdef".into()));

            Locker::new(&tool)
                .insert_install_record(&resolved_spec("20", "20.0.0", false), &record)
                .unwrap();

            let records = load_node_records(sandbox.path());

            assert_eq!(records.len(), 2);
            assert!(records.contains(&record));
            // Other platforms are updated when they install
            assert!(records.contains(&other_platform));
        }
    }

    mod insert_record_for_existing_install {
        use super::*;
        use proto_core::ToolManifestVersion;

        fn save_installed_record(tool: &mut Tool, version: &str, record: LockRecord) {
            tool.inventory.manifest.versions.insert(
                VersionSpec::parse(version).unwrap(),
                ToolManifestVersion {
                    lock: Some(record),
                    ..Default::default()
                },
            );
        }

        /// A record as the install of the version saved it in the manifest.
        fn installed_record(checksum: &str) -> LockRecord {
            let mut record = make_record("20.0.0", "20", Some(host_platform())).for_manifest();
            record.checksum = Some(Checksum::sha256(checksum.into()));
            record.source = Some("https://nodejs.org/dist".into());
            record
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn inserts_the_record_saved_by_the_install() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "[settings]\nlockfile = true");

            let mut tool = create_tool_in_sandbox(sandbox.path()).await;
            save_installed_record(&mut tool, "20.0.0", installed_record("installed"));

            Locker::new(&tool)
                .insert_record_for_existing_install(&resolved_spec("^20", "20.0.0", true))
                .unwrap();

            let mut expected = make_record("20.0.0", "^20", Some(host_platform()));
            expected.checksum = Some(Checksum::sha256("installed".into()));

            // Without the source, like records of installs
            assert_eq!(load_node_records(sandbox.path()), [expected]);
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn inserts_a_record_without_checksum_when_install_saved_none() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "[settings]\nlockfile = true");

            let tool = create_tool_in_sandbox(sandbox.path()).await;

            Locker::new(&tool)
                .insert_record_for_existing_install(&resolved_spec("^20", "20.0.0", true))
                .unwrap();

            assert_eq!(
                load_node_records(sandbox.path()),
                [make_record("20.0.0", "^20", Some(host_platform()))]
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn ignores_the_record_saved_by_an_install_for_another_backend() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "[settings]\nlockfile = true");

            let mut tool = create_tool_in_sandbox(sandbox.path()).await;
            let mut record = installed_record("installed");
            record.backend = Some(Id::raw("asdf"));
            save_installed_record(&mut tool, "20.0.0", record);

            Locker::new(&tool)
                .insert_record_for_existing_install(&resolved_spec("^20", "20.0.0", true))
                .unwrap();

            assert_eq!(
                load_node_records(sandbox.path()),
                [make_record("20.0.0", "^20", Some(host_platform()))]
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn ignores_the_record_saved_by_an_install_for_another_platform() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "[settings]\nlockfile = true");

            let mut tool = create_tool_in_sandbox(sandbox.path()).await;
            let mut record = installed_record("installed");
            record.os = Some(other_os());
            save_installed_record(&mut tool, "20.0.0", record);

            Locker::new(&tool)
                .insert_record_for_existing_install(&resolved_spec("^20", "20.0.0", true))
                .unwrap();

            assert_eq!(
                load_node_records(sandbox.path()),
                [make_record("20.0.0", "^20", Some(host_platform()))]
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn keeps_an_existing_record() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "[settings]\nlockfile = true");

            let existing = make_record("20.1.0", "^20", Some(host_platform()));
            save_node_records(sandbox.path(), vec![existing.clone()]);

            let mut tool = create_tool_in_sandbox(sandbox.path()).await;
            save_installed_record(&mut tool, "20.0.0", installed_record("installed"));

            Locker::new(&tool)
                .insert_record_for_existing_install(&resolved_spec("^20", "20.0.0", true))
                .unwrap();

            assert_eq!(load_node_records(sandbox.path()), [existing]);
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn replaces_a_record_for_another_version_when_updating() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "[settings]\nlockfile = true");

            save_node_records(
                sandbox.path(),
                vec![make_record("20.1.0", "^20", Some(host_platform()))],
            );

            let mut tool = create_tool_in_sandbox(sandbox.path()).await;
            save_installed_record(&mut tool, "20.0.0", installed_record("installed"));

            Locker::new(&tool)
                .insert_record_for_existing_install(&resolved_spec("^20", "20.0.0", false))
                .unwrap();

            let mut expected = make_record("20.0.0", "^20", Some(host_platform()));
            expected.checksum = Some(Checksum::sha256("installed".into()));

            assert_eq!(load_node_records(sandbox.path()), [expected]);
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn keeps_a_record_for_the_same_version_when_updating() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "[settings]\nlockfile = true");

            let mut existing = make_record("20.0.0", "^20", Some(host_platform()));
            existing.checksum = Some(Checksum::sha256("locked".into()));
            save_node_records(sandbox.path(), vec![existing.clone()]);

            let mut tool = create_tool_in_sandbox(sandbox.path()).await;
            save_installed_record(&mut tool, "20.0.0", installed_record("installed"));

            Locker::new(&tool)
                .insert_record_for_existing_install(&resolved_spec("^20", "20.0.0", false))
                .unwrap();

            assert_eq!(load_node_records(sandbox.path()), [existing]);
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn no_op_when_no_lockfile_config() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "");

            let mut tool = create_tool_in_sandbox(sandbox.path()).await;
            save_installed_record(&mut tool, "20.0.0", installed_record("installed"));

            Locker::new(&tool)
                .insert_record_for_existing_install(&resolved_spec("^20", "20.0.0", true))
                .unwrap();

            assert!(!sandbox.path().join(".protolock").exists());
        }
    }

    mod verify_locked_record_with {
        use super::*;

        const DOWNLOAD: &[u8] = b"download";

        fn hash(content: &[u8], algorithm: ChecksumAlgorithm) -> Checksum {
            hash_reader(content, &[algorithm]).unwrap().remove(0)
        }

        fn record(checksum: Checksum) -> LockRecord {
            LockRecord {
                checksum: Some(checksum),
                ..Default::default()
            }
        }

        // Returns the result, and the algorithms that were hashed with
        async fn verify(
            install: Checksum,
            locked: Checksum,
        ) -> (
            Result<Option<Checksum>, ProtoLockError>,
            Vec<ChecksumAlgorithm>,
        ) {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "");

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let hashed = RefCell::new(vec![]);

            let mut spec = ToolSpec::parse("20.0.0").unwrap();
            spec.version_locked = Some(record(locked));

            let result = Locker::new(&tool).verify_locked_record_with(
                &spec,
                &record(install),
                Some(&|algorithm| {
                    hashed.borrow_mut().push(algorithm);

                    Ok(hash(DOWNLOAD, algorithm))
                }),
            );

            (result, hashed.into_inner())
        }

        fn assert_mismatch(
            result: Result<Option<Checksum>, ProtoLockError>,
            actual: &Checksum,
            expected: &Checksum,
        ) {
            match result {
                Err(ProtoLockError::MismatchedChecksum {
                    checksum,
                    lockfile_checksum,
                }) => {
                    assert_eq!(checksum, actual.to_string());
                    assert_eq!(lockfile_checksum, expected.to_string());
                }
                result => panic!("Expected a mismatch, received {result:?}"),
            };
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn doesnt_hash_again_for_the_same_algorithm() {
            let checksum = hash(DOWNLOAD, ChecksumAlgorithm::Sha256);
            let other = Checksum::sha256("other".into());

            let (result, hashed) = verify(checksum.clone(), checksum.clone()).await;

            assert_eq!(result.unwrap(), None);
            assert!(hashed.is_empty());

            let (result, hashed) = verify(other.clone(), checksum.clone()).await;

            assert_mismatch(result, &other, &checksum);
            assert!(hashed.is_empty());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn hashes_again_with_the_locked_algorithm() {
            for (install, locked) in [
                (ChecksumAlgorithm::Sha256, ChecksumAlgorithm::Sha512),
                (ChecksumAlgorithm::Sha512, ChecksumAlgorithm::Sha256),
            ] {
                let install = hash(DOWNLOAD, install);
                let expected = hash(DOWNLOAD, locked);
                let (result, hashed) = verify(install.clone(), expected.clone()).await;

                assert_eq!(result.unwrap(), Some(expected));
                assert_eq!(hashed, vec![locked]);

                // Locked for another download
                let expected = hash(b"other", locked);
                let (result, _) = verify(install, expected.clone()).await;

                assert_mismatch(result, &hash(DOWNLOAD, locked), &expected);
            }
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn hashes_again_when_only_the_install_has_a_public_key() {
            for install in [
                Checksum::gpg("key".into()),
                Checksum::minisign("key".into()),
            ] {
                for algorithm in [ChecksumAlgorithm::Sha256, ChecksumAlgorithm::Sha512] {
                    let expected = hash(DOWNLOAD, algorithm);
                    let (result, _) = verify(install.clone(), expected.clone()).await;

                    assert_eq!(result.unwrap(), Some(expected));

                    let expected = hash(b"other", algorithm);
                    let (result, _) = verify(install.clone(), expected.clone()).await;

                    assert_mismatch(result, &hash(DOWNLOAD, algorithm), &expected);
                }
            }
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn mismatches_when_a_different_public_key_is_locked() {
            for locked in [
                Checksum::gpg("key".into()),
                Checksum::minisign("key".into()),
            ] {
                // The same key still passes
                let (result, hashed) = verify(locked.clone(), locked.clone()).await;

                assert_eq!(result.unwrap(), None);
                assert!(hashed.is_empty());

                for install in [
                    hash(DOWNLOAD, ChecksumAlgorithm::Sha256),
                    hash(DOWNLOAD, ChecksumAlgorithm::Sha512),
                    Checksum::gpg("other".into()),
                    Checksum::minisign("other".into()),
                ] {
                    let (result, hashed) = verify(install.clone(), locked.clone()).await;

                    assert_mismatch(result, &install, &locked);
                    assert!(hashed.is_empty());
                }
            }
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn replaces_a_weak_checksum_that_matches() {
            for (install, locked) in [
                (ChecksumAlgorithm::Sha256, ChecksumAlgorithm::Md5),
                (ChecksumAlgorithm::Sha256, ChecksumAlgorithm::Sha1),
                (ChecksumAlgorithm::Sha512, ChecksumAlgorithm::Md5),
                (ChecksumAlgorithm::Sha1, ChecksumAlgorithm::Md5),
                (ChecksumAlgorithm::Md5, ChecksumAlgorithm::Sha1),
            ] {
                let install = hash(DOWNLOAD, install);
                let (result, hashed) = verify(install.clone(), hash(DOWNLOAD, locked)).await;

                // The install's checksum is recorded
                assert_eq!(result.unwrap(), None);
                assert_eq!(hashed, vec![locked]);

                // Locked for another download
                let expected = hash(b"other", locked);
                let (result, _) = verify(install, expected.clone()).await;

                assert_mismatch(result, &hash(DOWNLOAD, locked), &expected);
            }
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn never_replaces_a_checksum_with_a_weaker_one() {
            for install in [
                hash(DOWNLOAD, ChecksumAlgorithm::Md5),
                hash(DOWNLOAD, ChecksumAlgorithm::Sha1),
            ] {
                for locked in [ChecksumAlgorithm::Sha256, ChecksumAlgorithm::Sha512] {
                    let locked = hash(DOWNLOAD, locked);
                    let (result, _) = verify(install.clone(), locked.clone()).await;

                    assert_eq!(result.unwrap(), Some(locked));
                }
            }

            // A public key doesn't identify the download
            for install in [
                Checksum::gpg("key".into()),
                Checksum::minisign("key".into()),
            ] {
                for locked in [ChecksumAlgorithm::Md5, ChecksumAlgorithm::Sha1] {
                    let locked = hash(DOWNLOAD, locked);
                    let (result, _) = verify(install.clone(), locked.clone()).await;

                    assert_eq!(result.unwrap(), Some(locked));
                }
            }
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn errors_when_hashing_again_fails() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "");

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let mut spec = ToolSpec::parse("20.0.0").unwrap();
            spec.version_locked = Some(record(hash(DOWNLOAD, ChecksumAlgorithm::Sha512)));

            let result = Locker::new(&tool).verify_locked_record_with(
                &spec,
                &record(hash(DOWNLOAD, ChecksumAlgorithm::Sha256)),
                Some(&|_| {
                    Err(ProtoLockError::FailedRehash {
                        path: "download".into(),
                        error: Box::new(ProtoVerifyError::from(std::io::Error::other("failed"))),
                    })
                }),
            );

            assert!(matches!(result, Err(ProtoLockError::FailedRehash { .. })));
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn mismatches_different_algorithms_without_a_download() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "");

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let install = hash(DOWNLOAD, ChecksumAlgorithm::Sha256);

            for locked in [ChecksumAlgorithm::Sha512, ChecksumAlgorithm::Md5] {
                let locked = hash(DOWNLOAD, locked);

                let mut spec = ToolSpec::parse("20.0.0").unwrap();
                spec.version_locked = Some(record(locked.clone()));

                let error = Locker::new(&tool)
                    .verify_locked_record(&spec, &record(install.clone()))
                    .unwrap_err();

                assert_mismatch(Err(error), &install, &locked);
            }
        }
    }

    mod verify_locked_record {
        use super::*;

        #[tokio::test(flavor = "multi_thread")]
        async fn passes_when_no_locked_record() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "");

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let locker = Locker::new(&tool);

            let spec = ToolSpec::parse("20.0.0").unwrap();
            let install_record = make_record("20.0.0", "20.0.0", None);

            // No locked record means verification passes
            locker.verify_locked_record(&spec, &install_record).unwrap();
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn passes_when_checksums_match() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "");

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let locker = Locker::new(&tool);

            let checksum = Checksum::sha256("abc123".into());

            // Set up a spec with version_locked containing a checksum
            let mut spec = ToolSpec::parse("20.0.0").unwrap();
            spec.version_locked = Some(LockRecord {
                checksum: Some(checksum.clone()),
                ..Default::default()
            });

            let install_record = LockRecord {
                checksum: Some(checksum),
                ..Default::default()
            };

            locker.verify_locked_record(&spec, &install_record).unwrap();
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn fails_when_checksums_mismatch() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "");

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let locker = Locker::new(&tool);

            let mut spec = ToolSpec::parse("20.0.0").unwrap();
            spec.version_locked = Some(LockRecord {
                checksum: Some(Checksum::sha256("expected_hash".into())),
                ..Default::default()
            });

            let install_record = LockRecord {
                checksum: Some(Checksum::sha256("actual_hash".into())),
                ..Default::default()
            };

            let result = locker.verify_locked_record(&spec, &install_record);
            assert!(result.is_err());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn passes_when_only_install_has_checksum() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "");

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let locker = Locker::new(&tool);

            let mut spec = ToolSpec::parse("20.0.0").unwrap();
            spec.version_locked = Some(LockRecord::default());

            let install_record = LockRecord {
                checksum: Some(Checksum::sha256("actual_hash".into())),
                ..Default::default()
            };

            // The checksum is added to the record after installing
            locker.verify_locked_record(&spec, &install_record).unwrap();
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn fails_when_immutable_and_only_install_has_checksum() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "");

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let locker = Locker::new(&tool);

            let mut spec = ToolSpec::parse("20.0.0").unwrap();
            spec.immutable = true;
            spec.version_locked = Some(LockRecord::default());

            let install_record = LockRecord {
                checksum: Some(Checksum::sha256("actual_hash".into())),
                ..Default::default()
            };

            assert!(matches!(
                locker.verify_locked_record(&spec, &install_record),
                Err(ProtoLockError::ImmutableMissingChecksum { .. })
            ));
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn passes_when_immutable_and_neither_has_checksum() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "");

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let locker = Locker::new(&tool);

            let mut spec = ToolSpec::parse("20.0.0").unwrap();
            spec.immutable = true;
            spec.version_locked = Some(LockRecord::default());

            // Like a native install that doesn't produce a checksum,
            // there's nothing to verify against
            locker
                .verify_locked_record(&spec, &LockRecord::default())
                .unwrap();
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn skips_verification_when_different_backends() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "");

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let locker = Locker::new(&tool);

            let mut spec = ToolSpec::parse("20.0.0").unwrap();
            spec.version_locked = Some(LockRecord {
                backend: Some(Id::raw("proto")),
                checksum: Some(Checksum::sha256("expected_hash".into())),
                ..Default::default()
            });

            let install_record = LockRecord {
                backend: Some(Id::raw("asdf")),
                checksum: Some(Checksum::sha256("different_hash".into())),
                ..Default::default()
            };

            // Different backends, should skip verification
            locker.verify_locked_record(&spec, &install_record).unwrap();
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn fails_on_os_mismatch() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "");

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let locker = Locker::new(&tool);

            let mut spec = ToolSpec::parse("20.0.0").unwrap();
            spec.version_locked = Some(LockRecord {
                os: Some(SystemOS::Linux),
                ..Default::default()
            });

            let install_record = LockRecord {
                os: Some(SystemOS::MacOS),
                ..Default::default()
            };

            let result = locker.verify_locked_record(&spec, &install_record);
            assert!(result.is_err());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn fails_on_arch_mismatch() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "");

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let locker = Locker::new(&tool);

            let mut spec = ToolSpec::parse("20.0.0").unwrap();
            spec.version_locked = Some(LockRecord {
                arch: Some(SystemArch::X64),
                ..Default::default()
            });

            let install_record = LockRecord {
                arch: Some(SystemArch::Arm64),
                ..Default::default()
            };

            let result = locker.verify_locked_record(&spec, &install_record);
            assert!(result.is_err());
        }
    }

    mod get_resolved_locked_record {
        use super::*;

        #[tokio::test(flavor = "multi_thread")]
        async fn returns_version_locked_from_spec() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "");

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let locker = Locker::new(&tool);

            let record = LockRecord {
                version: Some(VersionSpec::parse("20.0.0").unwrap()),
                checksum: Some(Checksum::sha256("test".into())),
                ..Default::default()
            };

            let mut spec = ToolSpec::parse("20.0.0").unwrap();
            spec.version_locked = Some(record.clone());

            let result = locker.get_resolved_locked_record(&spec);
            assert!(result.is_some());
            assert_eq!(
                result.unwrap().checksum,
                Some(Checksum::sha256("test".into()))
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn returns_none_when_no_locked_data() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "");

            let tool = create_tool_in_sandbox(sandbox.path()).await;
            let locker = Locker::new(&tool);

            let spec = ToolSpec::parse("20.0.0").unwrap();
            let result = locker.get_resolved_locked_record(&spec);

            assert!(result.is_none());
        }
    }

    mod prune_orphaned_records {
        use super::*;

        fn create_env_in_sandbox(sandbox_path: &Path) -> ProtoEnvironment {
            create_env_in_sandbox_with_mode(sandbox_path, None)
        }

        fn create_env_in_sandbox_with_mode(
            sandbox_path: &Path,
            env_mode: Option<&str>,
        ) -> ProtoEnvironment {
            let mut proto = ProtoEnvironment::new_testing(sandbox_path).unwrap();
            proto.working_dir = sandbox_path.to_path_buf();
            // Don't inherit `PROTO_ENV` from the test process
            proto.env_mode = env_mode.map(|env| env.to_owned());
            proto
        }

        fn seed_lockfile(dir: &Path, records: &[(&str, &str)]) {
            seed_lockfile_at(&dir.join(".protolock"), records);
        }

        fn seed_lockfile_at(lock_path: &Path, records: &[(&str, &str)]) {
            let mut lock = ProtoLock::default();

            for (id, spec) in records {
                lock.tools.entry(Id::raw(id)).or_default().push(LockRecord {
                    spec: Some(UnresolvedVersionSpec::parse(spec).unwrap()),
                    os: Some(SystemOS::default()),
                    arch: Some(SystemArch::default()),
                    ..Default::default()
                });
            }

            lock.path = lock_path.to_path_buf();
            lock.save().unwrap();
        }

        fn get_specs(lock: &ProtoLock, id: &str) -> Vec<String> {
            lock.tools
                .get(id)
                .map(|records| {
                    records
                        .iter()
                        .map(|record| record.spec.as_ref().unwrap().to_string())
                        .collect()
                })
                .unwrap_or_default()
        }

        #[test]
        fn prunes_stale_records_for_configured_tools() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".prototools",
                "node = \"20\"\n\n[settings]\nlockfile = true",
            );
            seed_lockfile(
                sandbox.path(),
                &[("node", "20"), ("node", "18"), ("bun", "1")],
            );

            let proto = create_env_in_sandbox(sandbox.path());
            let pruned = Locker::prune_orphaned_records(&proto).unwrap();

            assert_eq!(pruned, 1);

            let lock = ProtoLock::load_from(sandbox.path()).unwrap();

            assert_eq!(get_specs(&lock, "node"), vec!["~20"]);

            // Not configured, so ad-hoc records are kept
            assert_eq!(get_specs(&lock, "bun"), vec!["~1"]);
        }

        #[test]
        fn does_nothing_when_no_versions_configured() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "[settings]\nlockfile = true");
            seed_lockfile(sandbox.path(), &[("node", "20"), ("node", "18")]);

            let proto = create_env_in_sandbox(sandbox.path());
            let pruned = Locker::prune_orphaned_records(&proto).unwrap();

            assert_eq!(pruned, 0);
            assert_eq!(
                get_specs(&ProtoLock::load_from(sandbox.path()).unwrap(), "node").len(),
                2
            );
        }

        #[test]
        fn does_nothing_when_lockfile_not_enabled() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "node = \"20\"");
            seed_lockfile(sandbox.path(), &[("node", "18")]);

            let proto = create_env_in_sandbox(sandbox.path());
            let pruned = Locker::prune_orphaned_records(&proto).unwrap();

            assert_eq!(pruned, 0);
        }

        #[test]
        fn removes_lockfile_when_all_records_are_pruned() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".prototools",
                "node = \"20\"\n\n[settings]\nlockfile = true",
            );
            seed_lockfile(sandbox.path(), &[("node", "18")]);

            let proto = create_env_in_sandbox(sandbox.path());
            let pruned = Locker::prune_orphaned_records(&proto).unwrap();

            assert_eq!(pruned, 1);
            assert!(!sandbox.path().join(".protolock").exists());
        }

        #[test]
        fn prunes_each_lockfile_against_its_own_config() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".prototools",
                "node = \"20\"\n\n[settings]\nlockfile = true",
            );
            sandbox.create_file(
                "nested/.prototools",
                "node = \"21\"\n\n[settings]\nlockfile = true",
            );
            seed_lockfile(sandbox.path(), &[("node", "20"), ("node", "19")]);
            seed_lockfile(
                &sandbox.path().join("nested"),
                &[("node", "21"), ("node", "20")],
            );

            let mut proto = create_env_in_sandbox(sandbox.path());
            proto.working_dir = sandbox.path().join("nested");

            let pruned = Locker::prune_orphaned_records(&proto).unwrap();

            assert_eq!(pruned, 2);
            assert_eq!(
                get_specs(&ProtoLock::load_from(sandbox.path()).unwrap(), "node"),
                vec!["~20"]
            );
            assert_eq!(
                get_specs(
                    &ProtoLock::load_from(sandbox.path().join("nested")).unwrap(),
                    "node"
                ),
                vec!["~21"]
            );
        }

        #[test]
        fn prunes_the_active_env_lockfile_against_its_own_config() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".prototools",
                "node = \"20\"\n\n[settings]\nlockfile = true",
            );
            sandbox.create_file(".prototools.dev", "node = \"22\"");

            seed_lockfile(sandbox.path(), &[("node", "20"), ("node", "19")]);
            seed_lockfile_at(
                &sandbox.path().join(".protolock.dev"),
                &[("node", "22"), ("node", "21")],
            );

            let proto = create_env_in_sandbox_with_mode(sandbox.path(), Some("dev"));
            let pruned = Locker::prune_orphaned_records(&proto).unwrap();

            assert_eq!(pruned, 2);

            // Each lockfile is scoped to the config that enabled it, so the
            // base spec doesn't protect records in the env lockfile
            assert_eq!(
                get_specs(&ProtoLock::load_from(sandbox.path()).unwrap(), "node"),
                vec!["~20"]
            );
            assert_eq!(
                get_specs(
                    &ProtoLock::load(sandbox.path().join(".protolock.dev")).unwrap(),
                    "node"
                ),
                vec!["~22"]
            );
        }

        #[test]
        fn doesnt_prune_env_lockfiles_that_are_not_active() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".prototools",
                "node = \"20\"\n\n[settings]\nlockfile = true",
            );
            sandbox.create_file(".prototools.dev", "node = \"22\"");

            seed_lockfile(sandbox.path(), &[("node", "20"), ("node", "19")]);
            seed_lockfile_at(&sandbox.path().join(".protolock.dev"), &[("node", "21")]);

            let proto = create_env_in_sandbox(sandbox.path());
            let pruned = Locker::prune_orphaned_records(&proto).unwrap();

            // Only the active configs are loaded, and lockfiles of inactive
            // environments are never touched by any flow
            assert_eq!(pruned, 1);
            assert_eq!(
                get_specs(
                    &ProtoLock::load(sandbox.path().join(".protolock.dev")).unwrap(),
                    "node"
                ),
                vec!["~21"]
            );
        }

        #[test]
        fn doesnt_prune_user_or_global_lockfiles() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".proto/.prototools",
                "node = \"20\"\n\n[settings]\nlockfile = true",
            );
            seed_lockfile(&sandbox.path().join(".proto"), &[("node", "18")]);

            let proto = create_env_in_sandbox(sandbox.path());
            let pruned = Locker::prune_orphaned_records(&proto).unwrap();

            assert_eq!(pruned, 0);
        }
    }
}

mod locker_libc {
    use super::*;
    use system_env::SystemLibc;

    fn linux_x64(libc: SystemLibc) -> SystemPlatform {
        SystemPlatform::new(SystemOS::Linux, SystemArch::X64).with_libc(libc)
    }

    fn save_lock(sandbox_path: &Path, records: impl IntoIterator<Item = LockRecord>) {
        let mut lock = ProtoLock::default();
        lock.tools
            .entry(Id::raw("node"))
            .or_default()
            .extend(records);
        lock.path = sandbox_path.join(".protolock");
        lock.save().unwrap();
    }

    fn load_records(sandbox_path: &Path) -> Vec<LockRecord> {
        ProtoLock::load_from(sandbox_path)
            .unwrap()
            .tools
            .remove(&Id::raw("node"))
            .unwrap_or_default()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn creates_locked_record_with_libc() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(".prototools", "");

        let tool = create_tool_for_platform(sandbox.path(), linux_x64(SystemLibc::Musl)).await;
        let record = tool.create_locked_record();

        assert_eq!(record.os, Some(SystemOS::Linux));
        assert_eq!(record.arch, Some(SystemArch::X64));
        assert_eq!(record.libc, Some(SystemLibc::Musl));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn resolves_record_for_current_libc() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(".prototools", "[settings]\nlockfile = true");

        save_lock(
            sandbox.path(),
            [
                make_record("20.5.0", "^20", Some(linux_x64(SystemLibc::Gnu))),
                make_record("20.0.0", "^20", Some(linux_x64(SystemLibc::Musl))),
            ],
        );

        let tool = create_tool_for_platform(sandbox.path(), linux_x64(SystemLibc::Musl)).await;
        let spec = ToolSpec::parse("^20").unwrap();
        let record = Locker::new(&tool)
            .resolve_locked_record(&spec)
            .unwrap()
            .unwrap();

        assert_eq!(record.version, Some(VersionSpec::parse("20.0.0").unwrap()));
        assert_eq!(record.libc, Some(SystemLibc::Musl));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn resolves_record_without_libc_for_backwards_compat() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(".prototools", "[settings]\nlockfile = true");

        let mut record = make_record("20.0.0", "^20", Some(linux_x64(SystemLibc::Unknown)));
        record.checksum = Some(Checksum::sha256("abcdef".into()));

        save_lock(sandbox.path(), [record]);

        let tool = create_tool_for_platform(sandbox.path(), linux_x64(SystemLibc::Musl)).await;
        let mut spec = ToolSpec::parse("^20").unwrap();
        spec.immutable = true;

        let record = Locker::new(&tool)
            .resolve_locked_record(&spec)
            .unwrap()
            .unwrap();

        // The record is used as-is, including its checksum
        assert_eq!(record.checksum, Some(Checksum::sha256("abcdef".into())));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn inherits_version_from_another_libc() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(".prototools", "[settings]\nlockfile = true");

        let mut record = make_record("20.0.0", "^20", Some(linux_x64(SystemLibc::Gnu)));
        record.checksum = Some(Checksum::sha256("abcdef".into()));

        save_lock(sandbox.path(), [record]);

        let tool = create_tool_for_platform(sandbox.path(), linux_x64(SystemLibc::Musl)).await;
        let spec = ToolSpec::parse("^20").unwrap();
        let record = Locker::new(&tool)
            .resolve_locked_record(&spec)
            .unwrap()
            .unwrap();

        // The gnu checksum is not valid for musl
        assert_eq!(record.version, Some(VersionSpec::parse("20.0.0").unwrap()));
        assert_eq!(record.libc, None);
        assert_eq!(record.checksum, None);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn errors_when_immutable_and_only_another_libc() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(".prototools", "[settings]\nlockfile = true");

        save_lock(
            sandbox.path(),
            [make_record(
                "20.0.0",
                "^20",
                Some(linux_x64(SystemLibc::Gnu)),
            )],
        );

        let tool = create_tool_for_platform(sandbox.path(), linux_x64(SystemLibc::Musl)).await;
        let mut spec = ToolSpec::parse("^20").unwrap();
        spec.immutable = true;

        let error = Locker::new(&tool).resolve_locked_record(&spec).unwrap_err();

        assert!(matches!(
            &error,
            ProtoLockError::ImmutableMissingPlatformRecord { platform, .. }
                if platform == "x64-linux-musl"
        ));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn inserts_separate_record_per_libc() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(".prototools", "[settings]\nlockfile = true");

        save_lock(
            sandbox.path(),
            [make_record(
                "20.0.0",
                "20.0.0",
                Some(linux_x64(SystemLibc::Gnu)),
            )],
        );

        let tool = create_tool_for_platform(sandbox.path(), linux_x64(SystemLibc::Musl)).await;

        Locker::new(&tool)
            .insert_record_into_lockfile(&make_record(
                "20.0.0",
                "20.0.0",
                Some(linux_x64(SystemLibc::Musl)),
            ))
            .unwrap();

        let records = load_records(sandbox.path());

        assert_eq!(records.len(), 2);
        assert_eq!(records[0].libc, Some(SystemLibc::Gnu));
        assert_eq!(records[1].libc, Some(SystemLibc::Musl));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn backfills_libc_into_record_without_one() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(".prototools", "[settings]\nlockfile = true");

        save_lock(
            sandbox.path(),
            [make_record(
                "20.0.0",
                "20.0.0",
                Some(linux_x64(SystemLibc::Unknown)),
            )],
        );

        let tool = create_tool_for_platform(sandbox.path(), linux_x64(SystemLibc::Musl)).await;

        Locker::new(&tool)
            .insert_record_into_lockfile(&make_record(
                "20.0.0",
                "20.0.0",
                Some(linux_x64(SystemLibc::Unknown)),
            ))
            .unwrap();

        let records = load_records(sandbox.path());

        assert_eq!(records.len(), 1);
        assert_eq!(records[0].libc, Some(SystemLibc::Musl));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn removes_version_only_for_current_libc() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(".prototools", "[settings]\nlockfile = true");

        save_lock(
            sandbox.path(),
            [
                make_record("20.0.0", "20.0.0", Some(linux_x64(SystemLibc::Gnu))),
                make_record("20.0.0", "20.0.0", Some(linux_x64(SystemLibc::Musl))),
            ],
        );

        let tool = create_tool_for_platform(sandbox.path(), linux_x64(SystemLibc::Musl)).await;

        Locker::new(&tool)
            .remove_version_from_lockfile(&VersionSpec::parse("20.0.0").unwrap())
            .unwrap();

        let records = load_records(sandbox.path());

        assert_eq!(records.len(), 1);
        assert_eq!(records[0].libc, Some(SystemLibc::Gnu));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn resolves_record_for_current_libc_over_record_without_libc() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(".prototools", "[settings]\nlockfile = true");

        // Both exist, for example after merging branches that used different
        // versions of proto, and the record without a libc is sorted first
        let mut record = make_record("20.0.0", "^20", Some(linux_x64(SystemLibc::Gnu)));
        record.checksum = Some(Checksum::sha256("abcdef".into()));

        save_lock(
            sandbox.path(),
            [
                make_record("20.0.0", "^20", Some(linux_x64(SystemLibc::Unknown))),
                record,
            ],
        );

        let tool = create_tool_for_platform(sandbox.path(), linux_x64(SystemLibc::Gnu)).await;
        let spec = ToolSpec::parse("^20").unwrap();
        let record = Locker::new(&tool)
            .resolve_locked_record(&spec)
            .unwrap()
            .unwrap();

        assert_eq!(record.libc, Some(SystemLibc::Gnu));
        assert_eq!(record.checksum, Some(Checksum::sha256("abcdef".into())));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn migrates_record_without_libc_into_existing_record() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(".prototools", "[settings]\nlockfile = true");

        // A record created before libcs were recorded, and a record for the
        // new spec that was just installed (with a libc)
        let mut installed = make_record("21.0.0", "21.0.0", Some(linux_x64(SystemLibc::Gnu)));
        installed.checksum = Some(Checksum::sha256("abcdef".into()));

        save_lock(
            sandbox.path(),
            [
                make_record("20.0.0", "^20", Some(linux_x64(SystemLibc::Unknown))),
                installed,
            ],
        );

        let tool = create_tool_for_platform(sandbox.path(), linux_x64(SystemLibc::Gnu)).await;

        Locker::new(&tool)
            .update_spec_in_lockfile(
                &UnresolvedVersionSpec::parse("^20").unwrap(),
                &UnresolvedVersionSpec::parse("21.0.0").unwrap(),
                &VersionSpec::parse("21.0.0").unwrap(),
            )
            .unwrap();

        let records = load_records(sandbox.path());

        assert_eq!(records.len(), 1);
        assert_eq!(records[0].libc, Some(SystemLibc::Gnu));
        assert_eq!(records[0].checksum, Some(Checksum::sha256("abcdef".into())));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn verify_fails_on_libc_mismatch() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(".prototools", "");

        let tool = create_tool_in_sandbox(sandbox.path()).await;
        let locker = Locker::new(&tool);

        let mut spec = ToolSpec::parse("20.0.0").unwrap();
        spec.version_locked = Some(LockRecord {
            libc: Some(SystemLibc::Gnu),
            ..Default::default()
        });

        let install_record = LockRecord {
            libc: Some(SystemLibc::Musl),
            ..Default::default()
        };

        assert!(matches!(
            locker.verify_locked_record(&spec, &install_record),
            Err(ProtoLockError::MismatchedLibc { .. })
        ));
    }
}

mod locker_variant {
    use super::*;

    fn variant_record(version: &str, variant: Option<&str>, checksum: Option<&str>) -> LockRecord {
        let mut record = make_record(version, "20", Some(host_platform()));
        record.variant = variant.map(|variant| variant.into());
        record.checksum = checksum.map(|checksum| Checksum::sha256(checksum.into()));
        record
    }

    fn save_lockfile(sandbox_path: &Path, records: Vec<LockRecord>) {
        let mut lock = ProtoLock::default();
        lock.tools.insert(Id::raw("node"), records);
        lock.path = sandbox_path.join(".protolock");
        lock.save().unwrap();
    }

    /// A spec that was resolved with the provided record, as during an install.
    fn resolved_spec(record: &LockRecord) -> ToolSpec {
        let mut spec = ToolSpec::parse("20").unwrap();
        spec.version = record.version.clone();
        spec.version_locked = Some(record.clone());
        spec
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn inserts_a_record_for_each_variant() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(".prototools", "[settings]\nlockfile = true");

        let tool = create_tool_in_sandbox(sandbox.path()).await;
        let locker = Locker::new(&tool);

        locker
            .insert_record_into_lockfile(&variant_record("20.0.0", None, Some("default")))
            .unwrap();
        locker
            .insert_record_into_lockfile(&variant_record("20.0.0", Some("baseline"), Some("b")))
            .unwrap();

        // A higher version only replaces the record of the same variant
        locker
            .insert_record_into_lockfile(&variant_record("20.1.0", Some("baseline"), Some("b2")))
            .unwrap();

        let lock = ProtoLock::load_from(sandbox.path()).unwrap();
        let records = lock.tools.get(&Id::raw("node")).unwrap();

        assert_eq!(records.len(), 2);
        assert_eq!(records[0].variant, None);
        assert_eq!(
            records[0].version,
            Some(VersionSpec::parse("20.0.0").unwrap())
        );
        assert_eq!(records[1].variant, Some("baseline".into()));
        assert_eq!(
            records[1].version,
            Some(VersionSpec::parse("20.1.0").unwrap())
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn resolves_the_highest_version_of_every_variant() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(".prototools", "[settings]\nlockfile = true");

        save_lockfile(
            sandbox.path(),
            vec![
                variant_record("20.0.0", Some("baseline"), Some("b")),
                variant_record("20.1.0", None, Some("default")),
            ],
        );

        let tool = create_tool_in_sandbox(sandbox.path()).await;
        let record = Locker::new(&tool)
            .resolve_locked_record(&ToolSpec::parse("20").unwrap())
            .unwrap()
            .unwrap();

        assert_eq!(record.version, Some(VersionSpec::parse("20.1.0").unwrap()));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn verifies_against_the_downloaded_variant() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(".prototools", "[settings]\nlockfile = true");

        let default = variant_record("20.0.0", None, Some("default"));
        let baseline = variant_record("20.0.0", Some("baseline"), Some("baseline"));

        save_lockfile(sandbox.path(), vec![default.clone(), baseline.clone()]);

        let tool = create_tool_in_sandbox(sandbox.path()).await;
        let locker = Locker::new(&tool);

        // Resolved with the default build's record, but downloaded the baseline
        let spec = resolved_spec(&default);

        locker.verify_locked_record(&spec, &baseline).unwrap();

        assert!(matches!(
            locker.verify_locked_record(
                &spec,
                &variant_record("20.0.0", Some("baseline"), Some("default")),
            ),
            Err(ProtoLockError::MismatchedChecksum { .. })
        ));
    }

    // An auto-install requests the exact version that was resolved from the
    // lockfile, while the records are keyed by the configured spec
    #[tokio::test(flavor = "multi_thread")]
    async fn verifies_against_the_downloaded_variant_when_requesting_the_resolved_version() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(".prototools", "[settings]\nlockfile = true");

        let default = variant_record("20.0.0", None, Some("default"));
        let baseline = variant_record("20.0.0", Some("baseline"), Some("baseline"));

        save_lockfile(sandbox.path(), vec![default.clone(), baseline.clone()]);

        let tool = create_tool_in_sandbox(sandbox.path()).await;
        let locker = Locker::new(&tool);

        let mut spec = ToolSpec::new_resolved(VersionSpec::parse("20.0.0").unwrap());
        spec.version_locked = Some(default);
        spec.immutable = true;

        locker.verify_locked_record(&spec, &baseline).unwrap();

        assert!(matches!(
            locker.verify_locked_record(
                &spec,
                &variant_record("20.0.0", Some("baseline"), Some("default")),
            ),
            Err(ProtoLockError::MismatchedChecksum { .. })
        ));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn doesnt_verify_against_another_version_of_the_variant() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(".prototools", "[settings]\nlockfile = true");

        let default = variant_record("20.1.0", None, Some("default"));

        save_lockfile(
            sandbox.path(),
            vec![
                default.clone(),
                variant_record("20.0.0", Some("baseline"), Some("old")),
            ],
        );

        let tool = create_tool_in_sandbox(sandbox.path()).await;

        // The baseline record is for 20.0.0, so its checksum can't verify 20.1.0
        Locker::new(&tool)
            .verify_locked_record(
                &resolved_spec(&default),
                &variant_record("20.1.0", Some("baseline"), Some("new")),
            )
            .unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn skips_verification_when_variant_isnt_locked() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(".prototools", "[settings]\nlockfile = true");

        let default = variant_record("20.0.0", None, Some("default"));

        save_lockfile(sandbox.path(), vec![default.clone()]);

        let tool = create_tool_in_sandbox(sandbox.path()).await;

        // Different checksum, but a different build, so it's added instead
        Locker::new(&tool)
            .verify_locked_record(
                &resolved_spec(&default),
                &variant_record("20.0.0", Some("baseline"), Some("baseline")),
            )
            .unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn errors_when_immutable_and_variant_isnt_locked() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(".prototools", "[settings]\nlockfile = true");

        let default = variant_record("20.0.0", None, Some("default"));

        save_lockfile(sandbox.path(), vec![default.clone()]);

        let tool = create_tool_in_sandbox(sandbox.path()).await;
        let mut spec = resolved_spec(&default);
        spec.immutable = true;

        let error = Locker::new(&tool)
            .verify_locked_record(
                &spec,
                &variant_record("20.0.0", Some("baseline"), Some("baseline")),
            )
            .unwrap_err();

        assert!(matches!(
            &error,
            ProtoLockError::ImmutableMissingVariantRecord { variant, .. } if variant == "baseline"
        ));
        assert!(error.to_string().contains("baseline"), "{error}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn errors_when_immutable_and_default_build_isnt_locked() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(".prototools", "[settings]\nlockfile = true");

        let baseline = variant_record("20.0.0", Some("baseline"), Some("baseline"));

        save_lockfile(sandbox.path(), vec![baseline.clone()]);

        let tool = create_tool_in_sandbox(sandbox.path()).await;
        let mut spec = resolved_spec(&baseline);
        spec.immutable = true;

        assert!(matches!(
            Locker::new(&tool).verify_locked_record(
                &spec,
                &variant_record("20.0.0", None, Some("default")),
            ),
            Err(ProtoLockError::ImmutableMissingVariantRecord { variant, .. }) if variant == "default"
        ));
    }
}
