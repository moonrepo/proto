use proto_core::layout::Store;
use starbase_sandbox::create_empty_sandbox;
use std::fs;

fn list_bin_dir(store: &Store) -> Vec<String> {
    let mut names = fs::read_dir(&store.bin_dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
        .collect::<Vec<_>>();

    names.sort();
    names
}

mod check_bin_linking {
    use super::*;

    #[test]
    fn passes_and_leaves_nothing_behind() {
        let sandbox = create_empty_sandbox();
        let store = Store::new(sandbox.path());

        store.check_bin_linking().unwrap();

        assert_eq!(fs::read_dir(&store.bin_dir).unwrap().count(), 0);
    }

    #[test]
    fn errors_if_bin_dir_is_unusable() {
        let sandbox = create_empty_sandbox();
        let store = Store::new(sandbox.path());

        sandbox.create_file("bin", "");

        assert!(store.check_bin_linking().is_err());
    }
}

mod link_bin {
    use super::*;

    #[test]
    fn creates_a_symlink_or_a_copy() {
        let sandbox = create_empty_sandbox();
        let store = Store::new(sandbox.path());
        let src_path = sandbox.path().join("tools/tool/1.0.0/tool");
        let bin_path = sandbox.path().join("bin/tool");

        sandbox.create_file("tools/tool/1.0.0/tool", "exe");
        fs::create_dir_all(&store.bin_dir).unwrap();

        store.link_bin(&bin_path, &src_path).unwrap();

        // Windows may not have access to create symlinks, so copies instead
        assert!(bin_path.is_symlink() || cfg!(windows));
        assert_eq!(fs::read_to_string(&bin_path).unwrap(), "exe");
    }

    #[test]
    fn replaces_an_existing_bin() {
        let sandbox = create_empty_sandbox();
        let store = Store::new(sandbox.path());
        let bin_path = store.bin_dir.join("tool");

        sandbox.create_file("tools/tool/1.0.0/tool", "old");
        sandbox.create_file("tools/tool/2.0.0/tool", "new");
        fs::create_dir_all(&store.bin_dir).unwrap();

        store
            .link_bin(&bin_path, &sandbox.path().join("tools/tool/1.0.0/tool"))
            .unwrap();
        store
            .link_bin(&bin_path, &sandbox.path().join("tools/tool/2.0.0/tool"))
            .unwrap();

        assert_eq!(fs::read_to_string(&bin_path).unwrap(), "new");
        assert_eq!(list_bin_dir(&store), ["tool"]);
    }

    #[test]
    fn replaces_an_existing_file() {
        let sandbox = create_empty_sandbox();
        let store = Store::new(sandbox.path());
        let bin_path = store.bin_dir.join("tool");

        sandbox.create_file("tools/tool/1.0.0/tool", "exe");
        sandbox.create_file("bin/tool", "file");

        store
            .link_bin(&bin_path, &sandbox.path().join("tools/tool/1.0.0/tool"))
            .unwrap();

        assert_eq!(fs::read_to_string(&bin_path).unwrap(), "exe");
        assert_eq!(list_bin_dir(&store), ["tool"]);
    }

    #[test]
    fn removes_the_temporary_file_if_it_cant_replace() {
        let sandbox = create_empty_sandbox();
        let store = Store::new(sandbox.path());
        let bin_path = store.bin_dir.join("tool");

        sandbox.create_file("tools/tool/1.0.0/tool", "exe");
        sandbox.create_file("bin/tool/file", "");

        // A file can't replace a directory that isn't empty
        assert!(
            store
                .link_bin(&bin_path, &sandbox.path().join("tools/tool/1.0.0/tool"))
                .is_err()
        );
        assert_eq!(list_bin_dir(&store), ["tool"]);
        assert!(bin_path.join("file").exists());
    }

    // Renaming over a file is only guaranteed to be atomic on Unix
    #[cfg(unix)]
    #[test]
    fn is_never_missing_while_being_replaced() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use std::thread;

        let sandbox = create_empty_sandbox();
        let store = Store::new(sandbox.path());
        let src_path = sandbox.path().join("tools/tool/1.0.0/tool");
        let bin_path = store.bin_dir.join("tool");

        sandbox.create_file("tools/tool/1.0.0/tool", "exe");
        fs::create_dir_all(&store.bin_dir).unwrap();
        store.link_bin(&bin_path, &src_path).unwrap();

        let done = Arc::new(AtomicBool::new(false));
        let missing = Arc::new(AtomicUsize::new(0));

        let reader = {
            let done = Arc::clone(&done);
            let missing = Arc::clone(&missing);
            let bin_path = bin_path.clone();

            thread::spawn(move || {
                while !done.load(Ordering::SeqCst) {
                    if fs::symlink_metadata(&bin_path).is_err() {
                        missing.fetch_add(1, Ordering::SeqCst);
                    }
                }
            })
        };

        for _ in 0..1000 {
            store.link_bin(&bin_path, &src_path).unwrap();
        }

        done.store(true, Ordering::SeqCst);
        reader.join().unwrap();

        assert_eq!(missing.load(Ordering::SeqCst), 0);
        assert_eq!(list_bin_dir(&store), ["tool"]);
    }

    #[cfg(unix)]
    #[test]
    fn can_be_replaced_concurrently() {
        use std::sync::Arc;
        use std::thread;

        let sandbox = create_empty_sandbox();
        let store = Arc::new(Store::new(sandbox.path()));
        let bin_path = store.bin_dir.join("tool");

        sandbox.create_file("tools/tool/1.0.0/tool", "exe");
        sandbox.create_file("tools/tool/2.0.0/tool", "exe");
        fs::create_dir_all(&store.bin_dir).unwrap();

        let handles = ["1.0.0", "2.0.0"]
            .into_iter()
            .map(|version| {
                let store = Arc::clone(&store);
                let bin_path = bin_path.clone();
                let src_path = sandbox.path().join("tools/tool").join(version).join("tool");

                thread::spawn(move || {
                    for _ in 0..500 {
                        store.link_bin(&bin_path, &src_path).unwrap();
                    }
                })
            })
            .collect::<Vec<_>>();

        for handle in handles {
            handle.join().unwrap();
        }

        assert_eq!(fs::read_to_string(&bin_path).unwrap(), "exe");
        assert_eq!(list_bin_dir(&store), ["tool"]);
    }

    #[cfg(windows)]
    #[test]
    fn copies_if_it_cant_link() {
        let sandbox = create_empty_sandbox();
        let store = Store::new(sandbox.path());
        let src_path = sandbox.path().join("tools/tool/1.0.0/tool.exe");
        let bin_path = sandbox.path().join("bin/tool.exe");

        sandbox.create_file("tools/tool/1.0.0/tool.exe", "exe");

        // The parent directory is missing, so the link fails, even with
        // access to symlinks, but the copy creates it
        store.link_bin(&bin_path, &src_path).unwrap();

        assert!(!bin_path.is_symlink());
        assert_eq!(fs::read_to_string(&bin_path).unwrap(), "exe");
    }

    #[cfg(unix)]
    #[test]
    fn errors_if_it_cant_link() {
        let sandbox = create_empty_sandbox();
        let store = Store::new(sandbox.path());
        let src_path = sandbox.path().join("tools/tool/1.0.0/tool");
        let bin_path = sandbox.path().join("bin/tool");

        sandbox.create_file("tools/tool/1.0.0/tool", "exe");

        assert!(store.link_bin(&bin_path, &src_path).is_err());
    }
}

mod create_inventory {
    use super::*;
    use proto_core::Id;
    use proto_core::layout::ProtoLayoutError;
    use proto_pdk_api::ToolInventoryOptions;

    #[test]
    fn creates_a_directory_per_id() {
        let sandbox = create_empty_sandbox();
        let store = Store::new(sandbox.path());

        for (id, name) in [
            ("node", "node"),
            ("npm__foo", "npm__foo"),
            ("-node-", "node"),
        ] {
            let inventory = store
                .create_inventory(&Id::raw(id), &ToolInventoryOptions::default())
                .unwrap();

            assert_eq!(inventory.dir, store.inventory_dir.join(name));
            assert_eq!(inventory.temp_dir, store.temp_dir.join(name));
        }
    }

    #[test]
    fn errors_for_ids_without_a_directory_name() {
        let sandbox = create_empty_sandbox();
        let store = Store::new(sandbox.path());

        // These would otherwise use the directory of every tool
        for id in [".", "..", "-", "@-", "*", "-.-"] {
            let result = store.create_inventory(&Id::raw(id), &ToolInventoryOptions::default());

            assert!(
                matches!(result, Err(ProtoLayoutError::InvalidDirName { .. })),
                "expected {id} to error"
            );
        }
    }
}
