#[cfg(not(target_os = "macos"))]
compile_error!("issw only supports macOS.");

mod tis;

use std::env;
use std::ffi::OsString;
use std::fmt;
use std::io::{self, Write};
use std::process::ExitCode;

use tis::{SourceInfo, SourceList};

const USAGE_EXIT_CODE: u8 = 2;

fn main() -> ExitCode {
    let Err(error) = run() else {
        return ExitCode::SUCCESS;
    };

    let mut stderr = io::stderr().lock();
    let _ = writeln!(stderr, "issw: {error}");
    if error.is_usage() {
        let _ = write_usage(&mut stderr);
        ExitCode::from(USAGE_EXIT_CODE)
    } else {
        ExitCode::FAILURE
    }
}

fn run() -> Result<(), Error> {
    match Command::parse(env::args_os().skip(1))? {
        Command::Help => write_usage(&mut io::stdout().lock())?,
        Command::List => {
            let list = SourceList::load()?;
            let mut stdout = io::stdout().lock();
            for source in list.infos() {
                write_source(&mut stdout, source)?;
            }
        }
        Command::Current => write_source(&mut io::stdout().lock(), &tis::current()?)?,
        Command::Switch(query) => {
            let list = SourceList::load()?;
            list.select(find_source(list.infos(), &query)?)?;
        }
    }
    Ok(())
}

#[derive(Debug, Eq, PartialEq)]
enum Command {
    Help,
    List,
    Current,
    Switch(String),
}

impl Command {
    fn parse(args: impl Iterator<Item = OsString>) -> Result<Self, Error> {
        let args = args
            .map(|arg| {
                arg.into_string()
                    .map_err(|_| Error::InvalidArgument("arguments must be valid UTF-8".to_owned()))
            })
            .collect::<Result<Vec<_>, _>>()?;

        let Some(command) = args.first() else {
            return Err(Error::MissingCommand);
        };

        match command.as_str() {
            "-h" | "--help" => {
                reject_extra_args(&args)?;
                Ok(Self::Help)
            }
            "list" => {
                reject_extra_args(&args)?;
                Ok(Self::List)
            }
            "current" => {
                reject_extra_args(&args)?;
                Ok(Self::Current)
            }
            command if command.starts_with('-') => {
                Err(Error::InvalidArgument(format!("unknown option: {command}")))
            }
            _ => Ok(Self::Switch(args.join(" "))),
        }
    }
}

fn reject_extra_args(args: &[String]) -> Result<(), Error> {
    if args.len() == 1 {
        Ok(())
    } else {
        Err(Error::InvalidArgument(format!(
            "`{}` does not accept extra arguments",
            args[0]
        )))
    }
}

/// Returns the index of the source whose id or name equals `query`, else of the only source whose
/// case-folded id or name contains it.
fn find_source(sources: &[SourceInfo], query: &str) -> Result<usize, Error> {
    if let Some(index) = sources
        .iter()
        .position(|source| source.id == query || source.name == query)
    {
        return Ok(index);
    }

    let query = fold_for_match(query);
    let mut matches = sources.iter().enumerate().filter(|(_, source)| {
        fold_for_match(&source.id).contains(&query) || fold_for_match(&source.name).contains(&query)
    });

    let Some((index, _)) = matches.next() else {
        return Err(Error::NoMatch);
    };

    if matches.next().is_some() {
        return Err(Error::AmbiguousMatch);
    }

    Ok(index)
}

fn fold_for_match(text: &str) -> String {
    let lower = text.to_lowercase();
    if lower.contains('ς') {
        lower.replace('ς', "σ")
    } else {
        lower
    }
}

fn write_source(out: &mut impl Write, source: &SourceInfo) -> io::Result<()> {
    writeln!(out, "{}\t{}", source.id, source.name)
}

fn write_usage(out: &mut impl Write) -> io::Result<()> {
    writeln!(out, "usage:")?;
    writeln!(out, "  issw list")?;
    writeln!(out, "  issw current")?;
    writeln!(out, "  issw <id-or-name>")
}

#[derive(Debug)]
enum Error {
    AmbiguousMatch,
    InvalidArgument(String),
    MissingCommand,
    NoMatch,
    Tis(tis::Error),
    Io(io::Error),
}

impl Error {
    fn is_usage(&self) -> bool {
        matches!(self, Self::InvalidArgument(_) | Self::MissingCommand)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AmbiguousMatch => write!(
                formatter,
                "multiple input sources matched; use `issw list` and pass an exact id or name"
            ),
            Self::InvalidArgument(message) => formatter.write_str(message),
            Self::MissingCommand => formatter.write_str("missing command"),
            Self::NoMatch => write!(
                formatter,
                "no input source matched; use `issw list` to see available sources"
            ),
            Self::Tis(error) => error.fmt(formatter),
            Self::Io(error) => error.fmt(formatter),
        }
    }
}

impl From<tis::Error> for Error {
    fn from(error: tis::Error) -> Self {
        Self::Tis(error)
    }
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_multi_word_switch_query() -> Result<(), Error> {
        assert_eq!(
            Command::parse(args(&["ABC", "-", "Extended"]))?,
            Command::Switch("ABC - Extended".to_owned())
        );
        Ok(())
    }

    #[test]
    fn rejects_extra_args_for_builtin_commands() {
        assert!(matches!(
            Command::parse(args(&["list", "extra"])),
            Err(Error::InvalidArgument(_))
        ));
    }

    #[test]
    fn substring_matching_requires_unique_match() -> Result<(), Error> {
        let sources = [
            source("us", "U.S."),
            source("us-international", "U.S. International"),
        ];

        assert_eq!(find_source(&sources, "U.S.")?, 0);
        assert!(matches!(
            find_source(&sources, "u.s"),
            Err(Error::AmbiguousMatch)
        ));
        Ok(())
    }

    #[test]
    fn substring_matching_ignores_sigma_position() -> Result<(), Error> {
        let sources = [source("el", "ΕΛΛΑΣ"), source("es", "ΙΣΠΑΝΙΑ")];

        assert!(matches!(
            find_source(&sources, "Σ"),
            Err(Error::AmbiguousMatch)
        ));
        assert_eq!(find_source(&sources, "ΙΣ")?, 1);
        Ok(())
    }

    fn args(values: &[&str]) -> impl Iterator<Item = OsString> {
        values
            .iter()
            .map(|value| OsString::from(*value))
            .collect::<Vec<_>>()
            .into_iter()
    }

    fn source(id: &str, name: &str) -> SourceInfo {
        SourceInfo {
            id: id.to_owned(),
            name: name.to_owned(),
        }
    }
}
