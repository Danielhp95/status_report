use std::io::IsTerminal;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let env = |k: &str| std::env::var(k).ok();
    let stdin = std::io::stdin();
    let tty = stdin.is_terminal();
    let code = agent_status::cli::main_with(args, &env, &mut stdin.lock(), &mut std::io::stdout().lock(), &mut std::io::stderr().lock(), tty);
    std::process::exit(code);
}
