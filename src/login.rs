//! Login is a per-user Windows setting, deliberately independent of members.json.
use crate::Board;
use slint::ComponentHandle;
use std::{env, io, path::Path};
use winreg::{
    RegKey,
    enums::{HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ},
    types::FromRegValue,
};

const VALUE: &str = "Dayward";
#[cfg(not(test))]
fn key_path() -> String {
    r"Software\Microsoft\Windows\CurrentVersion\Run".into()
}
#[cfg(test)]
pub fn key_path() -> String {
    format!(r"Software\Dayward.StartupTest.{}", std::process::id())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Launch {
    Manual,
    Login,
    Quiet,
}
impl Launch {
    pub fn current() -> Self {
        let mut args = env::args_os().skip(1);
        if args.next().as_deref() != Some("--login".as_ref()) {
            return Self::Manual;
        }
        if args.next().as_deref() == Some("--quiet".as_ref()) {
            Self::Quiet
        } else {
            Self::Login
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Entry {
    Off,
    Registered(bool),
    Moved,
}

fn command(exe: &Path, quiet: bool) -> io::Result<String> {
    let path = exe
        .to_str()
        .ok_or_else(|| io::Error::other("程序路径无法转换为文本"))?;
    let suffix = if quiet { " --quiet" } else { "" };
    let line = format!("\"{path}\" --login{suffix}");
    if line.encode_utf16().count() > 260 {
        return Err(io::Error::other("程序路径太长，请将循日移到较短的目录"));
    }
    Ok(line)
}

fn parse(line: &str, exe: &Path) -> io::Result<Entry> {
    let invalid = || io::Error::other("同名启动项由其他程序管理，已保留原设置");
    let (path, args) = line
        .strip_prefix('"')
        .and_then(|s| s.split_once('"'))
        .ok_or_else(invalid)?;
    let quiet = match args {
        " --login" => false,
        " --login --quiet" => true,
        _ => return Err(invalid()),
    };
    if Some(path) == exe.to_str() {
        Ok(Entry::Registered(quiet))
    } else if Path::new(path).is_absolute()
        && Path::new(path).file_name() == Some("dayward.exe".as_ref())
    {
        Ok(Entry::Moved)
    } else {
        Err(invalid())
    }
}

fn read(key: &RegKey, exe: &Path) -> io::Result<Entry> {
    match key.get_raw_value(VALUE) {
        Ok(value) if value.vtype == REG_SZ => parse(&String::from_reg_value(&value)?, exe),
        Ok(_) => Err(io::Error::other("同名启动项格式不同，已保留原设置")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Entry::Off),
        Err(e) => Err(e),
    }
}

fn status() -> io::Result<Entry> {
    let root = RegKey::predef(HKEY_CURRENT_USER);
    match root.open_subkey_with_flags(key_path(), KEY_QUERY_VALUE) {
        Ok(key) => read(&key, &env::current_exe()?),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Entry::Off),
        Err(e) => Err(e),
    }
}

fn change(enable: bool, quiet: bool, replace_moved: bool) -> io::Result<()> {
    let exe = env::current_exe()?;
    let root = RegKey::predef(HKEY_CURRENT_USER);
    let flags = KEY_QUERY_VALUE | KEY_SET_VALUE;
    let key = if enable {
        root.create_subkey_with_flags(key_path(), flags)?.0
    } else {
        root.open_subkey_with_flags(key_path(), flags)?
    };
    match read(&key, &exe)? {
        Entry::Moved if !enable || !replace_moved => {
            Err(io::Error::other("启动项已更改，请重新确认"))
        }
        _ if enable => key.set_value(VALUE, &command(&exe, quiet)?),
        Entry::Registered(_) => key.delete_value(VALUE),
        _ => Ok(()),
    }
}

fn refresh(ui: &Board) -> bool {
    let entry = status();
    ui.set_login_enabled(matches!(entry, Ok(Entry::Registered(_))));
    ui.set_quiet_login(matches!(entry, Ok(Entry::Registered(true))));
    ui.set_login_blocked(entry.is_err());
    let moved = matches!(entry, Ok(Entry::Moved));
    ui.set_login_status(match entry {
        Ok(Entry::Moved) => "启动项指向另一份循日。勾选后将改用当前程序。".into(),
        Err(e) => format!("无法管理启动项：{e}").into(),
        _ => "".into(),
    });
    moved
}

pub fn bind(ui: &Board) {
    use std::{cell::Cell, rc::Rc};
    let moved = Rc::new(Cell::new(false));
    let previous = moved.clone();
    let weak = ui.as_weak();
    ui.on_read_login(move || previous.set(refresh(&weak.unwrap())));
    let weak = ui.as_weak();
    ui.on_save_login(move || {
        let ui = weak.unwrap();
        let result = change(ui.get_login_enabled(), ui.get_quiet_login(), moved.get());
        moved.set(refresh(&ui));
        if let Err(e) = result {
            ui.set_login_status(format!("启动设置未保存：{e}").into());
        }
    });
    let weak = ui.as_weak();
    ui.on_startup_apps(move || {
        use std::ptr::null;
        use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
        let target = crate::desktop::wide("ms-settings:startupapps");
        let opened = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                null(),
                target.as_ptr(),
                null(),
                null(),
                SW_SHOWNORMAL,
            )
        };
        if opened as isize <= 32 {
            weak.unwrap()
                .set_login_status("请从 Windows 设置 → 应用 → 启动查看。".into());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quoted_commands_and_foreign_entries() {
        let exe = Path::new(r"D:\我的 软件\Dayward\dayward.exe");
        for quiet in [true, false] {
            let line = command(exe, quiet).unwrap();
            assert!(line.starts_with("\"D:\\我的 软件\\Dayward\\dayward.exe\" --login"));
            assert_eq!(parse(&line, exe).unwrap(), Entry::Registered(quiet));
            assert_eq!(
                parse(&line, Path::new(r"C:\dayward.exe")).unwrap(),
                Entry::Moved
            );
        }
        assert!(parse(r#""D:\other.exe" --login"#, exe).is_err());
        assert!(parse(r#""D:\dayward.exe" --extra"#, exe).is_err());
        assert!(command(Path::new(&"长".repeat(260)), false).is_err());
    }
}
