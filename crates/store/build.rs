// `sqlx::migrate!` watches only the migrations that existed when it last ran;
// this makes a new file in `migrations/` rebuild the crate.
fn main() {
    println!("cargo:rerun-if-changed=migrations");
}
