//! Writing a Windows command line from separated arguments.
//!
//! Windows hands a program one text, not a list. A program made with the usual C runtime
//! splits that text by fixed rules: white space separates, double quotes group, and a backslash
//! counts only in front of a double quote. This module writes the text so that those rules give
//! back exactly the arguments that went in.
//!
//! Plain code: it builds and is tested on every system.

/// Why a command line cannot be written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CmdlineError {
    /// A text holds a NUL character, which would end the command line early.
    Nul,
    /// The program path holds a double quote. No file name on Windows can.
    QuoteInProgram,
    /// Longer than Windows allows for one command line.
    TooLong,
}

/// The most characters (UTF-16 units) Windows takes as one command line, the ending NUL included.
pub const MAX_COMMAND_LINE: usize = 32_767;

/// One argument, quoted if it needs to be.
///
/// An argument without a space, a tab or a double quote is written as it is. Everything else
/// is put between double quotes: backslashes in front of a double quote are doubled and the
/// quote gets one more, and backslashes at the end are doubled so that they do not swallow
/// the closing quote.
pub fn quote_arg(arg: &str) -> String {
    let plain = !arg.is_empty() && !arg.chars().any(|c| matches!(c, ' ' | '\t' | '"'));
    if plain {
        return arg.to_owned();
    }
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    let mut backslashes = 0usize;
    for c in arg.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                // 2n + 1 backslashes and a quote give n backslashes and a quote.
                out.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            other => {
                out.extend(std::iter::repeat_n('\\', backslashes));
                out.push(other);
                backslashes = 0;
            }
        }
    }
    // 2n backslashes and the closing quote give n backslashes.
    out.extend(std::iter::repeat_n('\\', backslashes * 2));
    out.push('"');
    out
}

/// The arguments alone, each quoted as needed, with one space between them.
pub fn arguments(args: &[String]) -> Result<String, CmdlineError> {
    let mut out = String::new();
    for arg in args {
        if arg.contains('\0') {
            return Err(CmdlineError::Nul);
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&quote_arg(arg));
    }
    if out.encode_utf16().count() >= MAX_COMMAND_LINE {
        return Err(CmdlineError::TooLong);
    }
    Ok(out)
}

/// The whole command line: the program, always between double quotes, then the arguments.
pub fn command_line(program: &str, args: &[String]) -> Result<String, CmdlineError> {
    if program.contains('\0') {
        return Err(CmdlineError::Nul);
    }
    if program.contains('"') {
        return Err(CmdlineError::QuoteInProgram);
    }
    let rest = arguments(args)?;
    let mut out = String::with_capacity(program.len() + rest.len() + 3);
    out.push('"');
    out.push_str(program);
    out.push('"');
    if !rest.is_empty() {
        out.push(' ');
        out.push_str(&rest);
    }
    if out.encode_utf16().count() >= MAX_COMMAND_LINE {
        return Err(CmdlineError::TooLong);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|a| (*a).to_owned()).collect()
    }

    #[test]
    fn plain_arguments_stay_as_they_are() {
        for arg in ["/S", "--uninstall", "_?=C:\\Apps\\Notes", "a\\b\\", "/x{1}"] {
            assert_eq!(quote_arg(arg), arg);
        }
    }

    #[test]
    fn an_empty_argument_and_one_with_a_space_are_quoted() {
        assert_eq!(quote_arg(""), "\"\"");
        assert_eq!(quote_arg("two words"), "\"two words\"");
        assert_eq!(quote_arg("tab\there"), "\"tab\there\"");
    }

    #[test]
    fn backslashes_count_only_in_front_of_a_quote() {
        // A path with a space that ends in a backslash: the backslash is doubled, or it would
        // turn the closing quote into a part of the argument.
        assert_eq!(
            quote_arg("C:\\Program Files\\Notes\\"),
            "\"C:\\Program Files\\Notes\\\\\""
        );
        assert_eq!(quote_arg("say \"hi\""), "\"say \\\"hi\\\"\"");
        assert_eq!(quote_arg("a\\\"b"), "\"a\\\\\\\"b\"");
        // Backslashes in the middle of a quoted argument are left alone.
        assert_eq!(quote_arg("C:\\a b\\c"), "\"C:\\a b\\c\"");
    }

    #[test]
    fn the_program_is_always_quoted() {
        assert_eq!(
            command_line("C:\\Apps\\u.exe", &[]).unwrap(),
            "\"C:\\Apps\\u.exe\""
        );
        assert_eq!(
            command_line(
                "C:\\Program Files\\Notes\\unins000.exe",
                &strings(&["/LOG", "C:\\My Logs\\u.log"])
            )
            .unwrap(),
            "\"C:\\Program Files\\Notes\\unins000.exe\" /LOG \"C:\\My Logs\\u.log\""
        );
    }

    #[test]
    fn texts_that_cannot_be_a_command_line_are_refused() {
        assert_eq!(command_line("C:\\a\0b.exe", &[]), Err(CmdlineError::Nul));
        assert_eq!(
            command_line("C:\\a.exe", &strings(&["x\0y"])),
            Err(CmdlineError::Nul)
        );
        assert_eq!(
            command_line("C:\\a\".exe", &[]),
            Err(CmdlineError::QuoteInProgram)
        );
        let long = "x".repeat(MAX_COMMAND_LINE);
        assert_eq!(
            command_line("C:\\a.exe", std::slice::from_ref(&long)),
            Err(CmdlineError::TooLong)
        );
        assert_eq!(arguments(&[long]), Err(CmdlineError::TooLong));
    }
}
