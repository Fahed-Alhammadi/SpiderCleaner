use super::*;

const CODE: &str = "{A1B2C3D4-1111-2222-3333-444455556666}";

fn program(path: &str, args: &[&str]) -> Launch {
    Launch::Program {
        program: path.to_owned(),
        args: args.iter().map(|a| (*a).to_owned()).collect(),
    }
}

fn msi(code: &str) -> Launch {
    Launch::Msi {
        product_code: code.to_owned(),
    }
}

#[test]
fn a_product_code_has_one_exact_form() {
    assert!(is_product_code(CODE));
    assert!(is_product_code("{a1b2c3d4-1111-2222-3333-444455556666}"));
    for bad in [
        "",
        "A1B2C3D4-1111-2222-3333-444455556666",
        "{A1B2C3D4-1111-2222-3333-44445555666}",
        "{A1B2C3D4-1111-2222-3333-4444555566667}",
        "{A1B2C3D4_1111-2222-3333-444455556666}",
        "{G1B2C3D4-1111-2222-3333-444455556666}",
        "{A1B2C3D4-1111-2222-3333-444455556666} ",
        "{A1B2C3D4-1111-2222-3333-44445555666é}",
    ] {
        assert!(!is_product_code(bad), "{bad}");
    }
}

/// Forms found in the uninstall entries of real installers: Inno Setup, NSIS, InstallShield,
/// Squirrel, the Visual Studio bootstrapper, Chrome, Steam. Each is read into one program and
/// its separated arguments.
#[test]
fn real_world_forms_are_read_into_a_program_and_arguments() {
    let cases: &[(&str, Launch)] = &[
        (
            r#""C:\Program Files\7-Zip\Uninstall.exe""#,
            program(r"C:\Program Files\7-Zip\Uninstall.exe", &[]),
        ),
        (
            r"C:\Program Files\Notepad++\uninstall.exe",
            program(r"C:\Program Files\Notepad++\uninstall.exe", &[]),
        ),
        (
            r#""C:\Program Files\Git\unins000.exe""#,
            program(r"C:\Program Files\Git\unins000.exe", &[]),
        ),
        (
            r#""C:\Users\sam\AppData\Local\Programs\Microsoft VS Code\unins000.exe""#,
            program(
                r"C:\Users\sam\AppData\Local\Programs\Microsoft VS Code\unins000.exe",
                &[],
            ),
        ),
        (
            r#""C:\Program Files (x86)\Steam\uninstall.exe""#,
            program(r"C:\Program Files (x86)\Steam\uninstall.exe", &[]),
        ),
        (
            r#""C:\Program Files (x86)\Steam\steam.exe" steam://uninstall/220"#,
            program(
                r"C:\Program Files (x86)\Steam\steam.exe",
                &["steam://uninstall/220"],
            ),
        ),
        (
            r#""C:\Program Files (x86)\InstallShield Installation Information\{0A1B2C3D-0000-1111-2222-333344445555}\setup.exe" -runfromtemp -l0x0409 -removeonly"#,
            program(
                r"C:\Program Files (x86)\InstallShield Installation Information\{0A1B2C3D-0000-1111-2222-333344445555}\setup.exe",
                &["-runfromtemp", "-l0x0409", "-removeonly"],
            ),
        ),
        (
            r#""C:\Program Files\Mozilla Firefox\uninstall\helper.exe""#,
            program(
                r"C:\Program Files\Mozilla Firefox\uninstall\helper.exe",
                &[],
            ),
        ),
        (
            r#""C:\Users\sam\AppData\Local\Discord\Update.exe" --uninstall"#,
            program(
                r"C:\Users\sam\AppData\Local\Discord\Update.exe",
                &["--uninstall"],
            ),
        ),
        (
            r"C:\Users\sam\AppData\Local\slack\Update.exe --uninstall -s",
            program(
                r"C:\Users\sam\AppData\Local\slack\Update.exe",
                &["--uninstall", "-s"],
            ),
        ),
        (
            r#""C:\Program Files\VideoLAN\VLC\uninstall.exe""#,
            program(r"C:\Program Files\VideoLAN\VLC\uninstall.exe", &[]),
        ),
        (
            r"C:\Program Files\WinRAR\uninstall.exe",
            program(r"C:\Program Files\WinRAR\uninstall.exe", &[]),
        ),
        (
            r"C:\PROGRA~2\EXAMPL~1\uninstall.exe",
            program(r"C:\PROGRA~2\EXAMPL~1\uninstall.exe", &[]),
        ),
        (
            r#""C:\ProgramData\Package Cache\{d4cecf3b-b68f-4995-8840-52ea0fab646e}\VC_redist.x64.exe"  /uninstall"#,
            program(
                r"C:\ProgramData\Package Cache\{d4cecf3b-b68f-4995-8840-52ea0fab646e}\VC_redist.x64.exe",
                &["/uninstall"],
            ),
        ),
        (
            r#""C:\Program Files\Google\Chrome\Application\131.0.6778.86\Installer\setup.exe" --uninstall --channel=stable --system-level --verbose-logging"#,
            program(
                r"C:\Program Files\Google\Chrome\Application\131.0.6778.86\Installer\setup.exe",
                &[
                    "--uninstall",
                    "--channel=stable",
                    "--system-level",
                    "--verbose-logging",
                ],
            ),
        ),
        (
            r#""C:\Program Files\Example\uninst.exe" /LOG="C:\My Logs\example.log""#,
            program(
                r"C:\Program Files\Example\uninst.exe",
                &[r"/LOG=C:\My Logs\example.log"],
            ),
        ),
        (
            r"C:\Program Files\Example\unins000.exe /LOG",
            program(r"C:\Program Files\Example\unins000.exe", &["/LOG"]),
        ),
        (
            r#""D:\Games\Example\unins000.exe" /SILENT"#,
            program(r"D:\Games\Example\unins000.exe", &["/SILENT"]),
        ),
        (
            r#""C:\Program Files\Example\UNINSTALL.EXE""#,
            program(r"C:\Program Files\Example\UNINSTALL.EXE", &[]),
        ),
        (
            "C:/Tools/Example/uninstall.exe",
            program(r"C:\Tools\Example\uninstall.exe", &[]),
        ),
        (
            r#""C:\Program Files\\Example\uninst.exe""#,
            program(r"C:\Program Files\Example\uninst.exe", &[]),
        ),
        (
            r#""C:\Program Files\Example App\uninst.exe" _?=C:\Program Files\Example App"#,
            program(
                r"C:\Program Files\Example App\uninst.exe",
                &[r"_?=C:\Program", r"Files\Example", "App"],
            ),
        ),
        (
            r#"  "C:\Program Files\Example\uninst.exe" "one two" "" three  "#,
            program(
                r"C:\Program Files\Example\uninst.exe",
                &["one two", "", "three"],
            ),
        ),
        (
            r"C:\Program Files\Example.exe Tools\helper.exe.config\unins.exe /x",
            program(
                r"C:\Program Files\Example.exe",
                &[r"Tools\helper.exe.config\unins.exe", "/x"],
            ),
        ),
    ];
    assert!(cases.len() >= 20);
    for (text, expected) in cases {
        assert_eq!(
            parse_uninstall_string(text).as_ref(),
            Ok(expected),
            "{text}"
        );
    }
}

#[test]
fn msiexec_always_becomes_the_fixed_installer_command() {
    for text in [
        format!("MsiExec.exe /X{CODE}"),
        format!("MsiExec.exe /I{CODE}"),
        format!("msiexec /x {CODE}"),
        format!("msiexec.exe -x {CODE}"),
        format!("MSIEXEC.EXE /uninstall {CODE} /qn /norestart"),
        format!(r#""C:\WINDOWS\system32\MsiExec.exe" /X{CODE}"#),
        format!(r"C:\Windows\System32\msiexec.exe /x{CODE} /quiet"),
        format!(r"%SystemRoot%\System32\msiexec.exe /qb /X {CODE}"),
        format!(r#"MsiExec.exe /X"{CODE}""#),
        // Whatever path the entry names, the product code is all that is taken from it.
        format!(r"\\server\share\msiexec.exe /x {CODE}"),
    ] {
        assert_eq!(parse_uninstall_string(&text), Ok(msi(CODE)), "{text}");
    }
}

#[test]
fn msiexec_without_a_product_code_is_refused() {
    for text in [
        "msiexec".to_owned(),
        "MsiExec.exe".to_owned(),
        r"msiexec /x C:\Temp\setup.msi".to_owned(),
        "msiexec /i {not-a-product-code}".to_owned(),
        format!("msiexec /package {CODE}"),
        format!("msiexec {CODE}"),
        "msiexec /x %CODE%".to_owned(),
        "msiexec /x".to_owned(),
        r"msiexec /i https://example.com/a.msi /qn".to_owned(),
    ] {
        assert_eq!(
            parse_uninstall_string(&text),
            Err(CommandRefusal::MsiWithoutProductCode),
            "{text}"
        );
    }
}

#[test]
fn every_refused_form_is_refused_with_its_reason() {
    use CommandRefusal::*;
    let long = format!(r#""C:\Example\u.exe" {}"#, "x".repeat(MAX_UNINSTALL_STRING));
    let many = format!(r#""C:\Example\u.exe"{}"#, " a".repeat(MAX_ARGUMENTS + 1));
    let cases: &[(&str, CommandRefusal)] = &[
        ("", Empty),
        ("   ", Empty),
        ("\u{a0}", Empty),
        (&long, TooLong),
        (&many, TooManyArguments),
        // Control characters.
        ("\"C:\\Example\\u.exe\"\n/S", ControlCharacter),
        ("C:\\Example\\u.exe\t/S", ControlCharacter),
        ("C:\\Example\\u.exe\0", ControlCharacter),
        ("C:\\Example\\u\u{7f}.exe", ControlCharacter),
        // Variables.
        (r"%ProgramFiles%\Example\uninst.exe", Variable),
        (r#""%LOCALAPPDATA%\Example\uninst.exe""#, Variable),
        (r#""C:\Example\uninst.exe" %TEMP%"#, Variable),
        (r#""C:\Example\uninst.exe" /D=100%"#, Variable),
        // Quoting.
        (r#""C:\Example\uninst.exe"#, BadQuoting),
        (r#""C:\Example\uninst.exe"/S"#, BadQuoting),
        (r#""C:\Example\uninst.exe" "/S"#, BadQuoting),
        // Not a full path on a drive.
        ("uninstall.exe", NotAbsolute),
        (r".\uninstall.exe", NotAbsolute),
        (r"..\uninstall.exe", NotAbsolute),
        (r"Example\uninstall.exe /S", NotAbsolute),
        ("C:uninstall.exe", NotAbsolute),
        (r"\Example\uninstall.exe", NotAbsolute),
        (r"1:\Example\uninstall.exe", NotAbsolute),
        // Network and device paths.
        (r"\\server\share\uninstall.exe", NetworkPath),
        (r#""\\?\C:\Example\uninstall.exe""#, NetworkPath),
        (r"\\.\C:\Example\uninstall.exe", NetworkPath),
        ("//server/share/uninstall.exe", NetworkPath),
        // Paths Windows would read differently.
        (r#""C:\Example\..\Windows\uninstall.exe""#, BadPath),
        (r#""C:\Example\.\uninstall.exe""#, BadPath),
        (r#""C:\Example\uninstall.exe:hidden.exe""#, BadPath),
        (r"C:\Example\*.exe", BadPath),
        (r"C:\Example\unins???.exe", BadPath),
        (r#""C:\Example \uninstall.exe""#, BadPath),
        (r#""C:\Example.\uninstall.exe""#, BadPath),
        (r#""C:\Example\nul.exe""#, BadPath),
        (r#""C:\Example\COM1\uninstall.exe""#, BadPath),
        (r#""C:\Example\a|b.exe""#, BadPath),
        // Not an `.exe`.
        (r#""C:\Example\uninstall.bat""#, NotAnExe),
        (r#""C:\Example\uninstall.cmd""#, NotAnExe),
        (r#""C:\Example\uninstall.vbs""#, NotAnExe),
        (r#""C:\Example\uninstall.ps1""#, NotAnExe),
        (r#""C:\Example\uninstall.msi""#, NotAnExe),
        (r#""C:\Example\uninstall.com""#, NotAnExe),
        (r#""C:\Example\uninstall.lnk""#, NotAnExe),
        (r#""C:\Example\uninstall.scr""#, NotAnExe),
        (r"C:\Example\uninstall", NotAnExe),
        (r#""C:\Example\.exe""#, NotAnExe),
        (r#""C:\""#, NotAnExe),
        (r#""C:\Example\uninstall.exe.txt""#, NotAnExe),
        // Shells, script hosts and their like, with or without a path.
        ("cmd /c rd /s /q C:\\Example", ShellOrScriptHost),
        (r"cmd.exe /c C:\Example\uninstall.bat", ShellOrScriptHost),
        (
            r#""C:\Windows\System32\cmd.exe" /c "C:\Example\u.bat""#,
            ShellOrScriptHost,
        ),
        (
            r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe -File C:\Example\u.ps1",
            ShellOrScriptHost,
        ),
        (
            "powershell -Command Remove-Item C:\\Example",
            ShellOrScriptHost,
        ),
        (
            r#""C:\Program Files\PowerShell\7\pwsh.exe" -File C:\Example\u.ps1"#,
            ShellOrScriptHost,
        ),
        (r"wscript.exe C:\Example\u.vbs", ShellOrScriptHost),
        (r"cscript //nologo C:\Example\u.js", ShellOrScriptHost),
        ("mshta vbscript:Execute(1)", ShellOrScriptHost),
        (
            r"RunDll32 C:\PROGRA~1\COMMON~1\INSTAL~1\engine\6\INTEL3~1\Ctor.dll,LaunchSetup",
            ShellOrScriptHost,
        ),
        (
            r"C:\Windows\System32\rundll32.exe shell32.dll,Control_RunDLL",
            ShellOrScriptHost,
        ),
        (r"regsvr32 /u C:\Example\a.dll", ShellOrScriptHost),
        (r"reg delete HKCU\Software\Example /f", ShellOrScriptHost),
        (r"C:\Windows\explorer.exe C:\Example", ShellOrScriptHost),
        (
            r#""C:\Program Files\Java\bin\javaw.exe" -jar C:\Example\uninstaller.jar"#,
            ShellOrScriptHost,
        ),
        (
            r"C:\Windows\System32\shutdown.exe /s /t 0",
            ShellOrScriptHost,
        ),
        // Anything else in the system folder.
        (r"C:\Windows\System32\example.exe /remove", SystemFolder),
        (r#""C:\WINDOWS\SysWOW64\example.exe""#, SystemFolder),
        (r"D:\Windows\Sysnative\drivers\example.exe", SystemFolder),
    ];
    for (text, reason) in cases {
        assert_eq!(parse_uninstall_string(text), Err(*reason), "{text:?}");
    }
}

#[test]
fn the_list_of_refused_programs_is_sorted_lower_case_and_holds_the_named_ones() {
    let mut sorted = REFUSED_PROGRAMS.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted, REFUSED_PROGRAMS);
    assert!(
        REFUSED_PROGRAMS
            .iter()
            .all(|p| *p == p.to_ascii_lowercase() && !p.ends_with(".exe"))
    );
    for named in [
        "cmd",
        "powershell",
        "pwsh",
        "wscript",
        "cscript",
        "mshta",
        "rundll32",
        "regsvr32",
        "reg",
    ] {
        assert!(REFUSED_PROGRAMS.contains(&named), "{named}");
        // In any letter case and with any path.
        let text = format!(r"C:\Example\{}.EXE /x", named.to_ascii_uppercase());
        assert_eq!(
            parse_uninstall_string(&text),
            Err(CommandRefusal::ShellOrScriptHost),
            "{text}"
        );
    }
}

#[test]
fn arguments_are_separated_by_the_rules_of_windows() {
    let split = |text: &str| split_args(text).unwrap();
    assert_eq!(split(""), Vec::<String>::new());
    assert_eq!(split("   "), Vec::<String>::new());
    assert_eq!(split("a b  c"), ["a", "b", "c"]);
    assert_eq!(split(r#""a b" c"#), ["a b", "c"]);
    assert_eq!(split(r#"a"b c"d"#), ["ab cd"]);
    assert_eq!(split(r#""""#), [""]);
    // A backslash counts only in front of a double quote.
    assert_eq!(split(r"C:\a\b\ c"), [r"C:\a\b\", "c"]);
    assert_eq!(split(r#""C:\a b\\" c"#), [r"C:\a b\", "c"]);
    assert_eq!(split(r#"a\"b"#), [r#"a"b"#]);
    assert_eq!(split(r#"a\\"b c""#), [r"a\b c"]);
    assert_eq!(split(r#"a\\\"b"#), [r#"a\"b"#]);
    // Two double quotes inside a quoted part are one.
    assert_eq!(split(r#""a""b" c"#), [r#"a"b"#, "c"]);
    assert_eq!(split_args(r#"a "b"#), Err(CommandRefusal::BadQuoting));
}

/// What the parser reads, written back as a command line by the crate that starts programs,
/// must read as the same arguments again. So the uninstaller gets what the entry meant.
#[test]
fn arguments_survive_being_written_as_a_command_line_again() {
    use spidercleaner_winsys::cmdline;
    for text in [
        r#""C:\Program Files\Example\uninst.exe" /LOG="C:\My Logs\example.log" -x"#,
        r#""C:\Example\u.exe" "" "a b" c\ "d\\" e\"f "g""h""#,
        r"C:\Example\u.exe --uninstall -s",
        r#""C:\Example\u.exe" "C:\Program Files\Example\\""#,
    ] {
        let Ok(Launch::Program { program, args }) = parse_uninstall_string(text) else {
            panic!("not read: {text}");
        };
        let line = cmdline::command_line(&program, &args).unwrap();
        assert_eq!(
            parse_uninstall_string(&line),
            Ok(Launch::Program {
                program: program.clone(),
                args: args.clone()
            }),
            "{text} -> {line}"
        );
        assert_eq!(
            split_args(&cmdline::arguments(&args).unwrap()).unwrap(),
            args,
            "{text}"
        );
    }
}

#[test]
fn an_install_location_is_only_a_folder_to_look_at() {
    let folder = |p: &str| LookPath::Folder(p.to_owned());
    assert_eq!(look_path(None), LookPath::None);
    assert_eq!(look_path(Some("")), LookPath::None);
    assert_eq!(look_path(Some("  ")), LookPath::None);
    assert_eq!(look_path(Some(r#""""#)), LookPath::None);
    assert_eq!(
        look_path(Some(r"C:\Program Files\Example")),
        folder(r"C:\Program Files\Example")
    );
    assert_eq!(
        look_path(Some(r#""C:\Program Files\Example\""#)),
        folder(r"C:\Program Files\Example")
    );
    assert_eq!(
        look_path(Some(r"C:/Tools//Example/")),
        folder(r"C:\Tools\Example")
    );
    for bad in [
        r"C:\",
        "C:",
        r"Example\App",
        r"\\server\share\Example",
        r"\\?\C:\Example",
        r"%ProgramFiles%\Example",
        r"C:\Example\..\Windows",
        r"C:\Example\*",
        "C:\\Example\nApp",
        r"C:\Example:stream",
    ] {
        assert_eq!(look_path(Some(bad)), LookPath::Unusable, "{bad:?}");
    }
}

#[test]
fn more_interpreters_and_everything_below_the_windows_folder_are_refused() {
    use CommandRefusal::*;
    for (text, why) in [
        (r#"C:\Tools\py.exe -c "import os""#, ShellOrScriptHost),
        (r"C:\Python313\python3.exe x.py", ShellOrScriptHost),
        (r"C:\Python313\python3.13.exe x.py", ShellOrScriptHost),
        (r"C:\Python313\pythonw.exe x.py", ShellOrScriptHost),
        (
            r#""C:\Program Files\dotnet\dotnet.exe" C:\Users\u\x.dll"#,
            ShellOrScriptHost,
        ),
        (
            r#""C:\Program Files\Git\git-bash.exe" -c calc"#,
            ShellOrScriptHost,
        ),
        (
            r#""C:\Program Files\Git\usr\bin\mintty.exe" calc"#,
            ShellOrScriptHost,
        ),
        (r"C:\Tools\perl.exe -e 1", ShellOrScriptHost),
        (r"C:\Tools\ruby.exe -e 1", ShellOrScriptHost),
        (r"C:\Tools\php.exe -r 1", ShellOrScriptHost),
        (r"C:\Tools\deno.exe run x.ts", ShellOrScriptHost),
        (r"C:\Tools\bun.exe x.ts", ShellOrScriptHost),
        (r"C:\Tools\ssh.exe host cmd", ShellOrScriptHost),
        (r"C:\Tools\wt.exe cmd", ShellOrScriptHost),
        // Below the folder of Windows, whatever the program is called and on any drive.
        (r"C:\Windows\py.exe -c 1", ShellOrScriptHost),
        (r"C:\Windows\hh.exe C:\x.chm", ShellOrScriptHost),
        (r"C:\Windows\example.exe /remove", SystemFolder),
        (
            r"C:\Windows\Microsoft.NET\Framework64\v4.0.30319\example.exe /u",
            SystemFolder,
        ),
        (r"D:\WINDOWS\Installer\example.exe", SystemFolder),
    ] {
        assert_eq!(parse_uninstall_string(text), Err(why), "{text}");
    }
    // A folder that only starts like it is another folder.
    assert!(parse_uninstall_string(r"C:\Windows Tools\Example\uninstall.exe").is_ok());
    assert!(parse_uninstall_string(r"C:\Program Files\Windows\uninstall.exe").is_ok());
}

#[test]
fn the_shown_command_is_one_line_with_quotes_where_they_are_needed() {
    let launch = parse_uninstall_string(
        r#""C:\Program Files\Example Notes\unins000.exe" /LOG="C:\My Logs\u.log" "" -x"#,
    )
    .unwrap();
    assert_eq!(
        shown_command(&launch),
        r#""C:\Program Files\Example Notes\unins000.exe" "/LOG=C:\My Logs\u.log" "" -x"#
    );
    assert_eq!(
        shown_command(&Launch::Msi {
            product_code: CODE.to_owned()
        }),
        format!("msiexec.exe /x {CODE}")
    );
}

#[test]
fn the_file_a_value_names_is_read_without_judging_it() {
    for (text, expected) in [
        (
            r#""C:\Users\Me\AppData\Local\Programs\App\unins000.exe" /SILENT"#,
            Some(r"C:\Users\Me\AppData\Local\Programs\App\unins000.exe"),
        ),
        // Without quotes and with spaces, up to the `.exe`.
        (
            r"C:\Program Files\Some App\uninstall.exe /S _?=x",
            Some(r"C:\Program Files\Some App\uninstall.exe"),
        ),
        // An icon with its index.
        (r"C:\Apps\Tool\tool.exe,0", Some(r"C:\Apps\Tool\tool.exe")),
        (
            r"C:\Apps\Tool\tool.dll,-101",
            Some(r"C:\Apps\Tool\tool.dll"),
        ),
        (r#""C:/Apps/Tool/app.ico""#, Some(r"C:\Apps\Tool\app.ico")),
        // A program that would never be started is still a file an entry names.
        (
            r"C:\Windows\System32\cmd.exe /c del x",
            Some(r"C:\Windows\System32\cmd.exe"),
        ),
        // No full path on a drive at the start: nothing.
        ("MsiExec.exe /X{A1B2C3D4-1111-2222-3333-444455556666}", None),
        (r"%ProgramFiles%\App\unins.exe", None),
        (r"\\server\share\unins.exe", None),
        (r"C:\Apps\..\Windows\x.exe", None),
        ("", None),
        ("   ", None),
        (r#""C:\Apps\unclosed.exe"#, None),
    ] {
        assert_eq!(named_file(text).as_deref(), expected, "{text}");
    }
    assert_eq!(named_file(&"x".repeat(MAX_UNINSTALL_STRING + 1)), None);
}

#[test]
fn a_folder_is_found_in_any_text_by_the_end_of_its_path() {
    let needle = r"\programs\example notes";
    for hit in [
        r"C:\Users\Me\AppData\Local\Programs\Example Notes\app.exe",
        r#""C:\Users\Me\AppData\Local\Programs\Example Notes""#,
        r"C:\Users\Me\AppData\Local\Programs\Example Notes",
        r"C:/Users/Me/AppData/Local/PROGRAMS/EXAMPLE NOTES/app.exe,0",
        r"%LOCALAPPDATA%\Programs\Example Notes\unins000.exe /S",
        r#"rundll32.exe "C:\Users\LONGUS~1\AppData\Local\Programs\Example Notes\u.dll",Run"#,
        r"C:\\Users\\Me\\AppData\\Local\\Programs\\Example Notes\\app.exe",
        r"C:\Users\Me\AppData\Local\Programs\Example Notes,0",
        r"cmd /c rd /s /q 'C:\Users\Me\AppData\Local\Programs\Example Notes'",
        // Twice in the text, the first time as the start of another name.
        r"C:\Programs\Example Notes Pro\a.exe C:\Programs\Example Notes\b.exe",
    ] {
        assert!(text_names_folder(hit, needle), "{hit}");
    }
    for miss in [
        r"C:\Users\Me\AppData\Local\Programs\Example Notes Pro\app.exe",
        r"C:\Users\Me\AppData\Local\Programs\Example Notes2",
        r"C:\Users\Me\AppData\Local\Programs\Example\Notes\app.exe",
        r"C:\Users\Me\AppData\Local\MyPrograms\Example Notes\app.exe",
        "Example Notes",
        "",
    ] {
        // `MyPrograms\Example Notes` holds no `\programs\`: the needle starts at a name.
        assert!(!text_names_folder(miss, needle), "{miss}");
    }
    // No needle, no hit.
    assert!(!text_names_folder(r"C:\a\b", ""));
    assert!(!text_names_folder(r"C:\a\b", r"\"));
}

#[test]
fn the_file_and_the_number_of_an_icon_are_read_from_display_icon() {
    for (text, expected) in [
        // Quotes around a path with a space, then the number.
        (r#""C:\P F\a.exe",0"#, Some((r"C:\P F\a.exe", 0))),
        // No quotes, a space in the path, a resource identifier.
        (
            r"C:\Program Files\A\a.exe,-101",
            Some((r"C:\Program Files\A\a.exe", -101)),
        ),
        // No number: the first icon.
        (r"C:\a.ico", Some((r"C:\a.ico", 0))),
        // A comma in a folder name is part of the path.
        (r"C:\a,b\c.exe", Some((r"C:\a,b\c.exe", 0))),
        (r"C:\a,b\c.exe,3", Some((r"C:\a,b\c.exe", 3))),
        // The number inside the quotes, spaces around the parts, forward slashes.
        (r#""C:\P F\a.exe,2""#, Some((r"C:\P F\a.exe", 2))),
        (r#"  "C:\P F\a.exe" , 7  "#, Some((r"C:\P F\a.exe", 7))),
        (
            r"C:/Apps/Tool/lib.DLL, 4",
            Some((r"C:\Apps\Tool\lib.DLL", 4)),
        ),
        (r"C:\Apps\icons.icl,12", Some((r"C:\Apps\icons.icl", 12))),
        (r"C:\Apps\panel.CPL", Some((r"C:\Apps\panel.CPL", 0))),
        // A variable, a network path, a bare name, another kind of file.
        (r"%SystemRoot%\x.exe", None),
        (r"\\srv\s\a.exe", None),
        (r"\\?\C:\a.exe", None),
        ("a.exe", None),
        (r"C:\a.txt", None),
        // Everything else that is no icon.
        (r"C:a.exe", None),
        (r"C:\Apps\..\x.exe", None),
        (r"C:\Apps\noending", None),
        (r"C:\Apps\.exe", None),
        // What follows the last comma is no number: it stays part of the name, and that
        // name has no ending of an icon file.
        (r"C:\Apps\a.exe,", None),
        (r"C:\Apps\a.exe,99999999999", None),
        (r#""C:\Apps\a.exe" /icon"#, None),
        (r#""C:\Apps\a.exe",x"#, None),
        (r#""C:\Apps\unclosed.exe"#, None),
        (r#"C:\Apps\a"b.exe"#, None),
        ("C:\\Apps\\a\n.exe", None),
        ("", None),
        ("   ", None),
        (r#""""#, None),
    ] {
        let expected = expected.map(|(path, index): (&str, i32)| (path.to_owned(), index));
        assert_eq!(icon_source(text), expected, "{text}");
    }
    assert_eq!(
        icon_source(&format!(r"C:\{}.exe", "x".repeat(MAX_UNINSTALL_STRING))),
        None
    );
}

#[test]
fn an_icon_is_never_cut_at_a_space_the_way_a_command_is() {
    // `named_file` reads a command: it stops at the end of the program. An icon is one file.
    let text = r"C:\Program Files\Some App\app.exe /S,0";
    assert_eq!(icon_source(text), None);
    let quoted = r#""C:\Program Files\Some App\app.exe",0"#;
    assert_eq!(named_file(quoted), None);
    assert_eq!(
        icon_source(quoted),
        Some((r"C:\Program Files\Some App\app.exe".to_owned(), 0))
    );
}
