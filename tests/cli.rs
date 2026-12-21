use std::error::Error;
use std::process::{Command, Output};

const USAGE: &str = "usage:\n  issw list\n  issw current\n  issw <id-or-name>\n";

fn issw(args: &[&str]) -> std::io::Result<Output> {
    Command::new(env!("CARGO_BIN_EXE_issw")).args(args).output()
}

#[test]
fn bare_invocation_is_a_usage_error() -> Result<(), Box<dyn Error>> {
    let output = issw(&[])?;

    assert_eq!(output.status.code(), Some(2));
    assert_eq!(String::from_utf8(output.stdout)?, "");
    assert!(String::from_utf8(output.stderr)?.ends_with(USAGE));
    Ok(())
}

#[test]
fn help_prints_usage_to_stdout() -> Result<(), Box<dyn Error>> {
    let output = issw(&["--help"])?;

    assert!(output.status.success());
    assert_eq!(String::from_utf8(output.stdout)?, USAGE);
    assert_eq!(String::from_utf8(output.stderr)?, "");
    Ok(())
}
