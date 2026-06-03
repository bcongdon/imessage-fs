use clap::Parser;

fn main() {
    let root = imessage_fs::cli::Root::parse();
    let res = match root.command {
        imessage_fs::cli::Commands::Export(args) => imessage_fs::run_export(args),
        imessage_fs::cli::Commands::List(args) => imessage_fs::run_list(args),
    };
    if let Err(err) = res {
        eprintln!("{err:?}");
        std::process::exit(1);
    }
}
