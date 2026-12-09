use std::cell::Cell;
use std::mem::size_of;
use std::ptr;

use windows::core::{BSTR, Error, HRESULT, PCWSTR, Result, VARIANT};
use windows::Win32::Foundation::{E_FAIL, RPC_E_CHANGED_MODE, RPC_E_TOO_LATE};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
    CoInitializeSecurity, CoSetProxyBlanket, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL,
    RPC_C_AUTHN_LEVEL_DEFAULT, RPC_C_IMP_LEVEL_IMPERSONATE, SAFEARRAY,
};
use windows::Win32::System::Ole::{
    SafeArrayAccessData, SafeArrayCreateVector, SafeArrayGetLBound, SafeArrayGetUBound,
    SafeArrayUnaccessData,
};
use windows::Win32::System::Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE};
use windows::Win32::System::Variant::{VT_ARRAY, VT_I4, VT_UI1};
use windows::Win32::System::Wmi::{
    IEnumWbemClassObject, IWbemClassObject, IWbemLocator, IWbemServices,
    WBEM_FLAG_FORWARD_ONLY, WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_GENERIC_FLAG_TYPE,
    WBEM_S_TIMEDOUT, WbemLocator,
};

#[repr(C)]
struct RawVariantPtr {
    vt: u16,
    w_reserved1: u16,
    w_reserved2: u16,
    w_reserved3: u16,
    ptr_val: *mut SAFEARRAY,
    _pad: usize,
}

const _: () = assert!(size_of::<RawVariantPtr>() == size_of::<VARIANT>());

pub struct WmiClient {
    services: IWbemServices,
    gaming_path: BSTR,
    apge_path: BSTR,
    battery_path: Option<BSTR>,
    write_platform_verified: Cell<bool>,
}

impl WmiClient {
    pub fn connect() -> Result<Self> {
        unsafe {
            let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
            if hr.is_err() && hr != RPC_E_CHANGED_MODE {
                return Err(Error::from(hr));
            }

            if let Err(err) = CoInitializeSecurity(
                None,
                -1,
                None,
                None,
                RPC_C_AUTHN_LEVEL_DEFAULT,
                RPC_C_IMP_LEVEL_IMPERSONATE,
                None,
                EOAC_NONE,
                None,
            ) {
                if err.code() != RPC_E_TOO_LATE {
                    return Err(err);
                }
            }

            let services = connect_namespace("root\\WMI")?;
            let gaming_path = first_instance_relpath(&services, "AcerGamingFunction")?;
            let apge_path = first_instance_relpath(&services, "APGeAction")?;
            let battery_path = first_instance_relpath(&services, "BatteryControl").ok();

            Ok(Self {
                services,
                gaming_path,
                apge_path,
                battery_path,
                write_platform_verified: Cell::new(false),
            })
        }
    }

    pub fn exec_gaming_get(&self, method: &str, input: u32) -> Result<u64> {
        let out = self.exec_method(
            "AcerGamingFunction",
            &self.gaming_path,
            method,
            &[("gmInput", variant_u32(input))],
        )?;
        let v = get_prop(&out, "gmOutput")?;
        u64::try_from(&v)
    }

    pub fn exec_gaming_set(&self, method: &str, input: u64) -> Result<u32> {
        let out = self.exec_write_method(
            "AcerGamingFunction",
            &self.gaming_path,
            method,
            &[("gmInput", variant_u64(input))],
        )?;
        let v = get_prop(&out, "gmOutput")?;
        u32::try_from(&v)
    }

    pub fn exec_gaming_get_bytes(&self, method: &str, input: u32) -> Result<(u8, Vec<u8>)> {
        let out = self.exec_method(
            "AcerGamingFunction",
            &self.gaming_path,
            method,
            &[("gmInput", variant_u32(input))],
        )?;
        let ret = u16::try_from(&get_prop(&out, "gmReturn")?)? as u8;
        let bytes = variant_to_u8_vec(&get_prop(&out, "gmOutput")?)?;
        Ok((ret, bytes))
    }

    pub fn exec_gaming_set_bytes(&self, method: &str, bytes: &[u8]) -> Result<u32> {
        let input = variant_u8_array(bytes)?;
        let out = self.exec_write_method(
            "AcerGamingFunction",
            &self.gaming_path,
            method,
            &[("gmInput", input)],
        )?;
        let v = get_prop(&out, "gmOutput")?;
        u32::try_from(&v)
    }

    pub fn exec_apge_get(&self, input: u32) -> Result<u64> {
        let out = self.exec_method(
            "APGeAction",
            &self.apge_path,
            "GetFunction",
            &[("uiInput", variant_u32(input))],
        )?;
        let v = get_prop(&out, "uiOutput")?;
        u64::try_from(&v)
    }

    pub fn exec_apge_set(&self, input: u64) -> Result<u32> {
        let out = self.exec_write_method(
            "APGeAction",
            &self.apge_path,
            "SetFunction",
            &[("uiInput", variant_u64(input))],
        )?;
        let v = get_prop(&out, "uiOutput")?;
        u32::try_from(&v)
    }

    pub fn get_battery_health_status(&self) -> Result<(u8, Vec<u8>, Vec<u8>)> {
        let path = self
            .battery_path
            .as_ref()
            .ok_or_else(|| Error::new(HRESULT(-1), "BatteryControl WMI instance not found"))?;
        let reserved = variant_u8_array(&[0u8, 0u8])?;
        let out = self.exec_method(
            "BatteryControl",
            path,
            "GetBatteryHealthControlStatus",
            &[
                ("uBatteryNo", VARIANT::from(1u8)),
                ("uFunctionQuery", VARIANT::from(1u8)),
                ("uReserved", reserved),
            ],
        )?;
        let list = u16::try_from(&get_prop(&out, "uFunctionList")?)? as u8;
        let status = variant_to_u8_vec(&get_prop(&out, "uFunctionStatus")?)?;
        let ret = variant_to_u8_vec(&get_prop(&out, "uReturn")?)?;
        Ok((list, status, ret))
    }

    pub fn set_battery_health_control(&self, mask: u8, status: u8) -> Result<u16> {
        let path = self
            .battery_path
            .as_ref()
            .ok_or_else(|| Error::new(HRESULT(-1), "BatteryControl WMI instance not found"))?;
        let reserved = variant_u8_array(&[0u8; 5])?;
        let out = self.exec_write_method(
            "BatteryControl",
            path,
            "SetBatteryHealthControl",
            &[
                ("uBatteryNo", VARIANT::from(1u8)),
                ("uFunctionMask", VARIANT::from(mask)),
                ("uFunctionStatus", VARIANT::from(status)),
                ("uReservedIn", reserved),
            ],
        )?;
        u16::try_from(&get_prop(&out, "uReturn")?)
    }

    pub fn open_apge_event_stream(&self) -> Result<IEnumWbemClassObject> {
        unsafe {
            self.services.ExecNotificationQuery(
                &BSTR::from("WQL"),
                &BSTR::from("SELECT * FROM APGeEvent"),
                WBEM_GENERIC_FLAG_TYPE(WBEM_FLAG_FORWARD_ONLY.0 | WBEM_FLAG_RETURN_IMMEDIATELY.0),
                None,
            )
        }
    }

    pub fn poll_apge_event(
        enum_obj: &IEnumWbemClassObject,
        timeout_ms: i32,
    ) -> Result<Option<Vec<u8>>> {
        let mut objs: [Option<IWbemClassObject>; 1] = [None];
        let mut returned = 0u32;
        let hr = unsafe { enum_obj.Next(timeout_ms, &mut objs, &mut returned) };
        if hr.0 == WBEM_S_TIMEDOUT.0 || returned == 0 {
            return Ok(None);
        }
        if hr.is_err() {
            return Err(Error::from(hr));
        }
        let Some(obj) = objs[0].take() else {
            return Ok(None);
        };
        let detail = get_prop(&obj, "EventDetail")?;
        let bytes = variant_to_u8_vec(&detail)?;
        Ok(Some(bytes))
    }

    fn exec_write_method(
        &self,
        class_name: &str,
        obj_path: &BSTR,
        method: &str,
        args: &[(&str, VARIANT)],
    ) -> Result<IWbemClassObject> {
        if !self.write_platform_verified.get() {
            verify_write_platform()?;
            self.write_platform_verified.set(true);
        }
        self.exec_method(class_name, obj_path, method, args)
    }

    fn exec_method(
        &self,
        class_name: &str,
        obj_path: &BSTR,
        method: &str,
        args: &[(&str, VARIANT)],
    ) -> Result<IWbemClassObject> {
        unsafe {
            let mut class_obj = None;
            self.services.GetObject(
                &BSTR::from(class_name),
                WBEM_GENERIC_FLAG_TYPE(0),
                None,
                Some(&mut class_obj),
                None,
            )?;
            let class_obj = class_obj
                .ok_or_else(|| Error::new(HRESULT(-1), "GetObject returned null class"))?;

            let mut in_sig = None;
            class_obj.GetMethod(&BSTR::from(method), 0, &mut in_sig, ptr::null_mut())?;

            let in_params = if let Some(sig) = in_sig {
                let inst = sig.SpawnInstance(0)?;
                for (name, val) in args {
                    inst.Put(&BSTR::from(*name), 0, val, 0)?;
                }
                Some(inst)
            } else {
                None
            };

            let mut out_params = None;
            self.services.ExecMethod(
                obj_path,
                &BSTR::from(method),
                WBEM_GENERIC_FLAG_TYPE(0),
                None,
                in_params.as_ref(),
                Some(&mut out_params),
                None,
            )?;

            out_params.ok_or_else(|| Error::new(HRESULT(-1), "ExecMethod returned null out_params"))
        }
    }
}

fn connect_namespace(namespace: &str) -> Result<IWbemServices> {
    unsafe {
        let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
        let services = locator.ConnectServer(
            &BSTR::from(namespace),
            &BSTR::new(),
            &BSTR::new(),
            &BSTR::new(),
            0,
            &BSTR::new(),
            None,
        )?;
        CoSetProxyBlanket(
            &services,
            RPC_C_AUTHN_WINNT,
            RPC_C_AUTHZ_NONE,
            PCWSTR::null(),
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        )?;
        Ok(services)
    }
}

fn verify_write_platform() -> Result<()> {
    let (manufacturer, model, bios) = read_local_platform().map_err(|err| {
        Error::new(
            E_FAIL,
            format!(
                "Firmware changes are disabled. Windows WMI could not verify the computer model \
                 and BIOS. Check System Information and the Windows Management Instrumentation \
                 service. {err}"
            ),
        )
    })?;

    if supports_firmware_writes(&manufacturer, &model, &bios) {
        return Ok(());
    }

    Err(Error::new(
        E_FAIL,
        format!(
            "Firmware changes require Acer PHN16-71 with BIOS V1.20. \
             Detected manufacturer {manufacturer:?}, model {model:?}, BIOS {bios:?}."
        ),
    ))
}

fn read_local_platform() -> Result<(String, String, String)> {
    let services = connect_namespace("root\\CIMV2")?;
    let computer = first_instance(&services, "Win32_ComputerSystem")?;
    let bios = first_instance(&services, "Win32_BIOS")?;
    Ok((
        BSTR::try_from(&get_prop(&computer, "Manufacturer")?)?.to_string(),
        BSTR::try_from(&get_prop(&computer, "Model")?)?.to_string(),
        BSTR::try_from(&get_prop(&bios, "SMBIOSBIOSVersion")?)?.to_string(),
    ))
}

fn supports_firmware_writes(manufacturer: &str, model: &str, bios: &str) -> bool {
    let model = model.trim();
    let bios = bios.trim();
    manufacturer.trim().eq_ignore_ascii_case("Acer")
        && (model.eq_ignore_ascii_case("PHN16-71")
            || model.eq_ignore_ascii_case("Predator PHN16-71"))
        && (bios == "1.20" || bios.eq_ignore_ascii_case("V1.20"))
}

fn first_instance_relpath(services: &IWbemServices, class_name: &str) -> Result<BSTR> {
    let obj = first_instance(services, class_name)?;
    BSTR::try_from(&get_prop(&obj, "__RELPATH")?)
}

fn first_instance(services: &IWbemServices, class_name: &str) -> Result<IWbemClassObject> {
    unsafe {
        let enumerator = services.CreateInstanceEnum(
            &BSTR::from(class_name),
            WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
            None,
        )?;
        let mut objs: [Option<IWbemClassObject>; 1] = [None];
        let mut returned = 0u32;
        let hr = enumerator.Next(5000, &mut objs, &mut returned);
        if hr.is_err() {
            return Err(Error::from(hr));
        }
        objs[0]
            .take()
            .ok_or_else(|| Error::new(HRESULT(-1), format!("No WMI instance for {class_name}")))
    }
}

fn get_prop(obj: &IWbemClassObject, name: &str) -> Result<VARIANT> {
    unsafe {
        let mut val = VARIANT::default();
        obj.Get(&BSTR::from(name), 0, &mut val, None, None)?;
        Ok(val)
    }
}

fn variant_u32(val: u32) -> VARIANT {
    VARIANT::from(val as i32)
}

fn variant_u64(val: u64) -> VARIANT {
    // WMI COM requires CIM_UINT64 inputs as decimal VT_BSTR strings.
    VARIANT::from(BSTR::from(val.to_string()))
}

fn variant_u8_array(bytes: &[u8]) -> Result<VARIANT> {
    unsafe {
        let psa = SafeArrayCreateVector(VT_UI1, 0, bytes.len() as u32);
        if psa.is_null() {
            return Err(Error::new(HRESULT(-1), "SafeArrayCreateVector failed"));
        }
        if !bytes.is_empty() {
            let mut ptr_data = ptr::null_mut();
            SafeArrayAccessData(psa, &mut ptr_data)?;
            ptr::copy_nonoverlapping(bytes.as_ptr(), ptr_data.cast::<u8>(), bytes.len());
            SafeArrayUnaccessData(psa)?;
        }

        let mut var = VARIANT::default();
        let raw = &mut *(&mut var as *mut VARIANT).cast::<RawVariantPtr>();
        raw.vt = VT_ARRAY.0 | VT_UI1.0;
        raw.ptr_val = psa;
        Ok(var)
    }
}

fn variant_to_u8_vec(var: &VARIANT) -> Result<Vec<u8>> {
    unsafe {
        let raw = &*(var as *const VARIANT).cast::<RawVariantPtr>();
        let vt = raw.vt;
        if (vt & VT_ARRAY.0) == 0 {
            return Err(Error::new(
                HRESULT(-1),
                format!("Expected SAFEARRAY, got vt={vt}"),
            ));
        }
        let elem_vt = vt & !VT_ARRAY.0;
        let psa = raw.ptr_val;
        if psa.is_null() {
            return Ok(Vec::new());
        }
        let lbound = SafeArrayGetLBound(psa, 1)?;
        let ubound = SafeArrayGetUBound(psa, 1)?;
        if ubound < lbound {
            return Ok(Vec::new());
        }
        let count = (ubound - lbound + 1) as usize;
        let mut ptr_data = ptr::null_mut();
        SafeArrayAccessData(psa, &mut ptr_data)?;
        let out = if elem_vt == VT_UI1.0 {
            std::slice::from_raw_parts(ptr_data.cast::<u8>(), count).to_vec()
        } else if elem_vt == VT_I4.0 {
            std::slice::from_raw_parts(ptr_data.cast::<i32>(), count)
                .iter()
                .map(|&v| v as u8)
                .collect()
        } else {
            let _ = SafeArrayUnaccessData(psa);
            return Err(Error::new(
                HRESULT(-1),
                format!("Unsupported SAFEARRAY element vt={elem_vt}"),
            ));
        };
        SafeArrayUnaccessData(psa)?;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::supports_firmware_writes;

    #[test]
    fn accepts_the_supported_platform_with_normalized_bios() {
        for (manufacturer, model, bios) in [
            ("Acer", "Predator PHN16-71", "V1.20"),
            (" acer ", " phn16-71 ", " 1.20 "),
            ("ACER", "PREDATOR PHN16-71", "v1.20"),
        ] {
            assert!(supports_firmware_writes(manufacturer, model, bios));
        }
    }

    #[test]
    fn rejects_unverified_manufacturers_models_and_versions() {
        for (manufacturer, model, bios) in [
            ("Other", "Predator PHN16-71", "V1.20"),
            ("Acer", "Predator PHN16-710", "V1.20"),
            ("Acer", "Predator PHN16-71", "V1.21"),
            ("Acer", "Predator PHN16-71", "V1.20 beta"),
            ("Acer", "Predator PHN16-71", ""),
        ] {
            assert!(!supports_firmware_writes(manufacturer, model, bios));
        }
    }
}
