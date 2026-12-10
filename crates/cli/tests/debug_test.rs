use proto_core::test_utils::*;
use serde_json::{Value, json};

// Users paste the output of debug commands into issues
mod debug_secrets {
    use super::*;

    fn create_config_sandbox() -> ProtoSandbox {
        let sandbox = create_empty_proto_sandbox();
        sandbox.create_file(
            ".prototools",
            r#"
[env]
API_TOKEN = "fake-token"
NODE_ENV = "production"

[settings.http]
proxies = ["http://user:fake-pass@proxy.local:8080"]
"#,
        );
        sandbox
    }

    const SECRET_ENV: &[(&str, &str)] = &[
        ("PROTO_FAKE_TOKEN", "fake-token"),
        ("PROTO_FAKE_URL", "https://user:fake-pass@host.local"),
    ];

    #[test]
    fn config_redacts_credentials() {
        let sandbox = create_config_sandbox();

        let assert = sandbox.run_bin(|cmd| {
            cmd.args(["debug", "config"]);
        });
        let output = assert.output();

        assert!(!output.contains("fake-"), "{output}");
        assert!(output.contains(r#"API_TOKEN = "<redacted>""#), "{output}");
        assert!(output.contains(r#"NODE_ENV = "production""#), "{output}");
    }

    #[test]
    fn config_redacts_credentials_in_json() {
        let sandbox = create_config_sandbox();

        let assert = sandbox.run_bin(|cmd| {
            cmd.args(["debug", "config", "--json"]);
        });
        let stdout = assert.stdout();
        let output: Value = serde_json::from_str(&stdout).unwrap();

        assert!(!stdout.contains("fake-"), "{stdout}");
        assert_eq!(output["config"]["env"]["API_TOKEN"], json!("<redacted>"));
        assert_eq!(
            output["config"]["settings"]["http"]["proxies"],
            json!(["http://<redacted>@proxy.local:8080"])
        );

        // Keyed by the file's path, which may have its symlinks resolved
        let file = output["files"]
            .as_object()
            .unwrap()
            .values()
            .find(|file| file["env"].is_object())
            .unwrap();

        assert_eq!(file["env"]["API_TOKEN"], json!("<redacted>"));
        assert_eq!(
            file["settings"]["http"]["proxies"],
            json!(["http://<redacted>@proxy.local:8080"])
        );
    }

    #[test]
    fn config_reveals_credentials() {
        let sandbox = create_config_sandbox();

        let assert = sandbox.run_bin(|cmd| {
            cmd.args(["debug", "config", "--json", "--reveal"]);
        });
        let output: Value = serde_json::from_str(&assert.stdout()).unwrap();

        assert_eq!(output["config"]["env"]["API_TOKEN"], json!("fake-token"));
        assert_eq!(
            output["config"]["settings"]["http"]["proxies"],
            json!(["http://user:fake-pass@proxy.local:8080"])
        );
    }

    #[test]
    fn env_redacts_credentials() {
        let sandbox = create_empty_proto_sandbox();

        let assert = sandbox.run_bin(|cmd| {
            cmd.args(["debug", "env"]).envs(SECRET_ENV.iter().copied());
        });
        let output = assert.output();

        assert!(!output.contains("fake-"), "{output}");
        assert!(output.contains("PROTO_FAKE_TOKEN"), "{output}");

        let assert = sandbox.run_bin(|cmd| {
            cmd.args(["debug", "env", "--json"])
                .envs(SECRET_ENV.iter().copied());
        });
        let stdout = assert.stdout();
        let output: Value = serde_json::from_str(&stdout).unwrap();

        assert!(!stdout.contains("fake-"), "{stdout}");
        assert_eq!(
            output["env"]["vars"]["PROTO_FAKE_TOKEN"],
            json!("<redacted>")
        );
        assert_eq!(
            output["env"]["vars"]["PROTO_FAKE_URL"],
            json!("https://<redacted>@host.local")
        );
    }

    #[test]
    fn env_reveals_credentials() {
        let sandbox = create_empty_proto_sandbox();

        let assert = sandbox.run_bin(|cmd| {
            cmd.args(["debug", "env", "--json", "--reveal"])
                .envs(SECRET_ENV.iter().copied());
        });
        let output: Value = serde_json::from_str(&assert.stdout()).unwrap();

        assert_eq!(
            output["env"]["vars"]["PROTO_FAKE_TOKEN"],
            json!("fake-token")
        );
        assert_eq!(
            output["env"]["vars"]["PROTO_FAKE_URL"],
            json!("https://user:fake-pass@host.local")
        );
    }
}
