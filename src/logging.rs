use config::Config;

pub(crate) fn log_init(config: &Config) {
    if let Ok(log_path) = config.get_string("log_path") {
        log4rs::init_file(log_path, Default::default()).unwrap();
    } else {
        let stderr = log4rs::append::console::ConsoleAppender::builder()
            .target(log4rs::append::console::Target::Stderr)
            .encoder(Box::new(log4rs::encode::pattern::PatternEncoder::new("[{h({l})}]\t{m}{n}")))
            .build();

        let verbose = config.get_int("verbose").unwrap_or(2);
        let level = match verbose {
            0 => log::LevelFilter::Off,
            1 => log::LevelFilter::Warn,
            2 => log::LevelFilter::Info,
            3 => log::LevelFilter::Debug,
            _ => log::LevelFilter::Trace,
        };

        // The Node-RED log (`red_log`) filters with `logging.console` and formats its own line:
        // print it as it is, unless `--verbose 0` asks for silence.
        let node_red = log4rs::append::console::ConsoleAppender::builder()
            .target(log4rs::append::console::Target::Stderr)
            .encoder(Box::new(log4rs::encode::pattern::PatternEncoder::new("{m}{n}")))
            .build();
        let node_red_level = if level == log::LevelFilter::Off { level } else { log::LevelFilter::Trace };

        let config = log4rs::Config::builder()
            .appender(log4rs::config::Appender::builder().build("stderr", Box::new(stderr)))
            .appender(log4rs::config::Appender::builder().build("node-red", Box::new(node_red)))
            .logger(
                log4rs::config::Logger::builder()
                    .appender("node-red")
                    .additive(false)
                    .build(pnex_flow_core::runtime::red_log::CONSOLE_TARGET, node_red_level),
            )
            .build(log4rs::config::Root::builder().appender("stderr").build(level))
            .unwrap();

        let _ = log4rs::init_config(config).unwrap();
    }
}
