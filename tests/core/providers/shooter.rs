use super::endpoint;
use crate::shooter::API;
use std::{env, process::Command};

#[test]
fn loopback_redirect_is_limited_to_the_shooter_endpoint() {
    if env::var_os("SHOOTER_ENDPOINT_CHILD").is_none() {
        assert!(Command::new(env::current_exe().unwrap()).env("SHOOTER_ENDPOINT_CHILD","1").env("MYMEDIA_TEST_SHOOTER_PORT","8765")
 .args(["--exact","providers::shooter::tests::loopback_redirect_is_limited_to_the_shooter_endpoint"]).output().unwrap().status.success());
        return;
    }
    assert_eq!(endpoint("https://example.test"), "https://example.test");
    assert_eq!(endpoint(API), "http://127.0.0.1:8765/shooter");
}
