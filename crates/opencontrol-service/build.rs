fn main() {
    println!("cargo:rerun-if-env-changed=OPENCONTROL_SENTRY_DSN");
}
