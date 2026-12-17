//! COM interfaces are provided by the typed windows crate. Initialize on the
//! calling thread (wizard worker, CLI or Start menu), releasing interfaces first.
use windows::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, VARIANT_TRUE},
        NetworkManagement::WindowsFirewall::*,
        System::{Com::*, TaskScheduler::*, Variant::VARIANT},
        UI::Shell::{IShellLinkW, ShellLink},
    },
    core::{BSTR, HRESULT, HSTRING, Interface, Result, w},
};

fn com(action: impl FnOnce() -> Result<()>) -> std::result::Result<(), String> {
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok() }.map_err(|e| e.to_string())?;
    let result = action();
    unsafe { CoUninitialize() };
    result.map_err(|e| e.to_string())
}

pub(super) fn task(name: &str, action: Task<'_>) -> std::result::Result<(), String> {
    com(|| unsafe {
        let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        let empty = VARIANT::default();
        service.Connect(&empty, &empty, &empty, &empty)?;
        let folder = service.GetFolder(&BSTR::from("\\"))?;
        let name = BSTR::from(name);
        match action {
            Task::Register(xml) => {
                folder.RegisterTask(
                    &name,
                    &BSTR::from(xml),
                    TASK_CREATE_OR_UPDATE.0,
                    &empty,
                    &empty,
                    TASK_LOGON_INTERACTIVE_TOKEN,
                    &empty,
                )?;
            }
            Task::Start => {
                folder.GetTask(&name)?.Run(&empty)?;
            }
            Task::Stop => folder.GetTask(&name)?.Stop(0)?,
            Task::Delete => match folder.DeleteTask(&name, 0) {
                Err(e) if e.code() == HRESULT::from_win32(ERROR_FILE_NOT_FOUND.0) => (),
                result => result?,
            },
        }
        Ok(())
    })
}

pub(super) enum Task<'a> {
    Register(&'a str),
    Start,
    Stop,
    Delete,
}

pub(super) fn shortcut() -> std::result::Result<(), String> {
    com(|| unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let exe = HSTRING::from(super::installed_exe().as_path());
        link.SetPath(&exe)?;
        link.SetIconLocation(&exe, 0)?;
        link.SetDescription(w!("Sideroute"))?;
        let file: IPersistFile = link.cast()?;
        file.Save(&HSTRING::from(super::start_menu_shortcut().as_path()), true)
    })
}

pub(super) fn firewall(install: bool) -> std::result::Result<(), String> {
    com(|| unsafe {
        let policy: INetFwPolicy2 = CoCreateInstance(&NetFwPolicy2, None, CLSCTX_INPROC_SERVER)?;
        let rules = policy.Rules()?;
        // INetFwRules indexes by display name, including for the old PowerShell rule.
        let name = BSTR::from("Sideroute (UDP)");
        let exe = super::installed_exe().to_string_lossy().into_owned();
        match rules.Item(&name) {
            Ok(rule) => {
                if !rule
                    .ApplicationName()?
                    .to_string()
                    .eq_ignore_ascii_case(&exe)
                {
                    return Err(windows::core::Error::new(
                        windows::Win32::Foundation::E_UNEXPECTED,
                        "Unexpected Sideroute firewall rule",
                    ));
                }
                rules.Remove(&name)?;
            }
            Err(e) if e.code() == HRESULT::from_win32(ERROR_FILE_NOT_FOUND.0) => (),
            Err(e) => return Err(e),
        }
        if install {
            let rule: INetFwRule = CoCreateInstance(&NetFwRule, None, CLSCTX_INPROC_SERVER)?;
            rule.SetName(&name)?;
            rule.SetApplicationName(&BSTR::from(exe.as_str()))?;
            rule.SetProtocol(NET_FW_IP_PROTOCOL_UDP.0)?;
            rule.SetDirection(NET_FW_RULE_DIR_IN)?;
            rule.SetAction(NET_FW_ACTION_BLOCK)?;
            rule.SetProfiles(NET_FW_PROFILE2_ALL.0)?;
            rule.SetEnabled(VARIANT_TRUE)?;
            rules.Add(&rule)?;
        }
        Ok(())
    })
}
