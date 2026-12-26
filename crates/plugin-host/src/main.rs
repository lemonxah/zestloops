fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    zest_host::process::prepare();
    let args: Vec<String> = std::env::args().skip(1).collect();
    zest_host::process::run(&args);
}
