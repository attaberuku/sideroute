//! Only the process changing the filter owns this dynamic WFP session.
//! BFE removes its filters on close or process termination, including a kill.
use crate::{procs, scope, state::Routes, tray::wide};
use std::{
    collections::BTreeSet,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, HANDLE},
    NetworkManagement::WindowsFilteringPlatform::*,
    Storage::FileSystem::GetLongPathNameW,
    System::Rpc::RPC_C_AUTHN_WINNT,
};

const SUBLAYER: windows_sys::core::GUID = windows_sys::core::GUID::from_u128(0xb731be13_e349_4fbd_8f14_bab5040ab194);

pub struct Guard(HANDLE);

impl Drop for Guard {
    fn drop(&mut self) {
        unsafe {
            FwpmEngineClose0(self.0);
        }
    }
}

fn check(status: u32) -> Result<(), String> {
    if status == 0 {
        Ok(())
    } else {
        Err(format!("Sideroute WFP: {status:#x}"))
    }
}

impl Guard {
    pub fn acquire(routes: &Routes) -> Result<Self, String> {
        // ALE_APP_ID identifies one image, not a ProxiFyre directory or
        // basename. Include dormant exact rules and every live match.
        let names = routes.names();
        let mut paths = BTreeSet::new();
        for app in &routes.apps {
            paths.extend(routes.related.get(app).into_iter().flatten().cloned());
        }
        for rule in &names {
            if scope::local(rule) && rule.to_ascii_lowercase().ends_with(".exe") {
                paths.insert(rule.clone());
            }
            if let Some(path) = routes
                .images
                .get(rule)
                .filter(|p| scope::local(p) && scope::covers(rule, p))
            {
                paths.insert(path.clone());
            }
        }
        for (pid, _, _) in procs::all_processes() {
            if let Some(path) = procs::image_path(pid) {
                if names.iter().any(|r| scope::covers(r, &path)) {
                    paths.insert(path);
                }
            }
        }

        // A launcher can supply an 8.3 alias (notably in TEMP). WFP may
        // classify the same executable under the expanded device path.
        let mut long = vec![0u16; 32768];
        let expanded: Vec<_> = paths
            .iter()
            .filter(|p| p.contains('~'))
            .filter_map(|path| {
                let len =
                    unsafe { GetLongPathNameW(wide(path).as_ptr(), long.as_mut_ptr(), long.len() as u32) } as usize;
                (len > 0 && len < long.len()).then(|| String::from_utf16_lossy(&long[..len]))
            })
            .collect();
        paths.extend(expanded);

        let session = FWPM_SESSION0 {
            flags: FWPM_SESSION_FLAG_DYNAMIC,
            ..Default::default()
        };
        let mut engine = null_mut();
        unsafe {
            check(FwpmEngineOpen0(
                null(),
                RPC_C_AUTHN_WINNT,
                null(),
                &session,
                &mut engine,
            ))?;
            let guard = Self(engine);
            // Closing the session also aborts an incomplete transaction.
            check(FwpmTransactionBegin0(engine, 0))?;
            // Other products can install higher-weight permits in the
            // universal sublayer. Give the block its own arbitration result.
            let mut label = wide("Sideroute (ProxiFyre)");
            let mut sublayer = FWPM_SUBLAYER0::default();
            sublayer.subLayerKey = SUBLAYER;
            sublayer.displayData.name = label.as_mut_ptr();
            sublayer.weight = u16::MAX;
            check(FwpmSubLayerAdd0(engine, &sublayer, null_mut()))?;
            for path in paths {
                let mut id = null_mut();
                let status = FwpmGetAppIdFromFileName0(wide(&path).as_ptr(), &mut id);
                // A remembered version may have been removed by an update.
                if matches!(status, ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) {
                    continue;
                }
                check(status)?;
                let result = guard.block(id);
                FwpmFreeMemory0((&mut id as *mut *mut FWP_BYTE_BLOB).cast());
                result?;
            }
            check(FwpmTransactionCommit0(engine))?;
            Ok(guard)
        }
    }

    fn block(&self, id: *mut FWP_BYTE_BLOB) -> Result<(), String> {
        let mut condition = FWPM_FILTER_CONDITION0::default();
        condition.fieldKey = FWPM_CONDITION_ALE_APP_ID;
        condition.matchType = FWP_MATCH_EQUAL;
        condition.conditionValue.r#type = FWP_BYTE_BLOB_TYPE;
        condition.conditionValue.Anonymous.byteBlob = id;
        // curl and other clients use loopback sockets for internal signalling.
        let mut external = FWPM_FILTER_CONDITION0::default();
        external.fieldKey = FWPM_CONDITION_FLAGS;
        external.matchType = FWP_MATCH_FLAGS_NONE_SET;
        external.conditionValue.r#type = FWP_UINT32;
        external.conditionValue.Anonymous.uint32 = FWP_CONDITION_FLAG_IS_LOOPBACK;
        let mut conditions = [condition, external];
        let mut label = wide("Sideroute (ProxiFyre)");
        for layer in [FWPM_LAYER_ALE_AUTH_CONNECT_V4, FWPM_LAYER_ALE_AUTH_CONNECT_V6] {
            let mut filter = FWPM_FILTER0::default();
            filter.displayData.name = label.as_mut_ptr();
            filter.layerKey = layer;
            filter.subLayerKey = SUBLAYER;
            filter.action.r#type = FWP_ACTION_BLOCK;
            filter.numFilterConditions = conditions.len() as u32;
            filter.filterCondition = conditions.as_mut_ptr();
            unsafe {
                check(FwpmFilterAdd0(self.0, &filter, null_mut(), null_mut()))?;
            }
        }
        Ok(())
    }
}
