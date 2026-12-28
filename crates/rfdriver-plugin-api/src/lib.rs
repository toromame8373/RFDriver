//! Per-device plugin DLL ABI (DESIGN Q21/Q22/Q40/Q59).
//!
//! A plugin exports one symbol, `rfdriver_plugin_descriptor`, returning a
//! pointer to a static [`RfPluginDescriptor`]. The descriptor carries the
//! ABI version and a JSON capability declaration. Version mismatch is
//! rejected with stage + code. No signature check (Q40).
//!
//! Real tuner open/tune/read entry points are intentionally not defined
//! yet: real-device control is undecided (Q254) and must not be guessed.

use rfdriver_core::error::{ErrorCode, RfError, RfResult, Stage};
use rfdriver_core::types::Capability;
use std::ffi::CStr;
use std::os::raw::c_char;
use std::path::Path;

/// Current plugin ABI version. Bump on incompatible descriptor changes.
pub const RF_PLUGIN_ABI_VERSION: u32 = 1;

pub const RF_PLUGIN_DESCRIPTOR_SYMBOL: &[u8] = b"rfdriver_plugin_descriptor";

/// C-compatible plugin descriptor. Strings are NUL-terminated UTF-8 and
/// must remain valid for the lifetime of the loaded library.
#[repr(C)]
pub struct RfPluginDescriptor {
    pub abi_version: u32,
    /// Plugin name, e.g. a model name.
    pub name: *const c_char,
    /// JSON encoding of `rfdriver_core::types::Capability`.
    pub capability_json: *const c_char,
}

// The descriptor is only read after loading; plugins must keep it static.
unsafe impl Send for RfPluginDescriptor {}
unsafe impl Sync for RfPluginDescriptor {}

pub type RfPluginDescriptorFn = unsafe extern "C" fn() -> *const RfPluginDescriptor;

#[derive(Debug, Clone, PartialEq)]
pub struct PluginInfo {
    pub name: String,
    pub capability: Capability,
}

/// Pure version check, shared by loader and tests.
pub fn check_abi_version(found: u32) -> RfResult<()> {
    if found == RF_PLUGIN_ABI_VERSION {
        Ok(())
    } else {
        Err(RfError::new(
            Stage::PluginLoad,
            ErrorCode::PLUGIN_ABI_MISMATCH,
            format!(
                "plugin ABI version {found} does not match host {RF_PLUGIN_ABI_VERSION}"
            ),
        ))
    }
}

unsafe fn read_c_string(ptr: *const c_char, what: &str) -> RfResult<String> {
    if ptr.is_null() {
        return Err(RfError::new(
            Stage::PluginLoad,
            ErrorCode::PLUGIN_DESCRIPTOR_INVALID,
            format!("plugin descriptor {what} is null"),
        ));
    }
    // SAFETY: caller guarantees a valid NUL-terminated string (ABI contract).
    let s = unsafe { CStr::from_ptr(ptr) };
    s.to_str().map(|s| s.to_string()).map_err(|_| {
        RfError::new(
            Stage::PluginLoad,
            ErrorCode::PLUGIN_DESCRIPTOR_INVALID,
            format!("plugin descriptor {what} is not UTF-8"),
        )
    })
}

/// Validate a descriptor obtained from a plugin.
pub fn validate_descriptor(desc: &RfPluginDescriptor) -> RfResult<PluginInfo> {
    check_abi_version(desc.abi_version)?;
    // SAFETY: descriptor pointers follow the ABI contract above.
    let name = unsafe { read_c_string(desc.name, "name")? };
    let capability_json = unsafe { read_c_string(desc.capability_json, "capability_json")? };
    let capability: Capability = serde_json::from_str(&capability_json).map_err(|e| {
        RfError::new(
            Stage::PluginLoad,
            ErrorCode::PLUGIN_DESCRIPTOR_INVALID,
            format!("capability_json: {e}"),
        )
    })?;
    Ok(PluginInfo { name, capability })
}

/// A loaded plugin library. Dropping it unloads the library.
pub struct LoadedPlugin {
    _library: libloading::Library,
    pub info: PluginInfo,
}

/// Load a plugin DLL/.so/.dylib and validate its descriptor.
///
/// This is only the loading frame: no tuner functions are called.
pub fn load_plugin(path: &Path) -> RfResult<LoadedPlugin> {
    if !path.exists() {
        return Err(RfError::new(
            Stage::PluginLoad,
            ErrorCode::PLUGIN_NOT_FOUND,
            format!("plugin not found: {}", path.display()),
        ));
    }
    // SAFETY: loading a user-placed plugin is the design (Q21/Q40, unsigned).
    let library = unsafe { libloading::Library::new(path) }.map_err(|e| {
        RfError::new(Stage::PluginLoad, ErrorCode::PLUGIN_NOT_FOUND, e.to_string())
    })?;
    let descriptor_fn: libloading::Symbol<RfPluginDescriptorFn> =
        // SAFETY: symbol type is the ABI contract.
        unsafe { library.get(RF_PLUGIN_DESCRIPTOR_SYMBOL) }.map_err(|_| {
            RfError::new(
                Stage::PluginLoad,
                ErrorCode::PLUGIN_SYMBOL_MISSING,
                "rfdriver_plugin_descriptor symbol missing",
            )
        })?;
    // SAFETY: plugin returns a static descriptor per ABI contract.
    let desc_ptr = unsafe { descriptor_fn() };
    if desc_ptr.is_null() {
        return Err(RfError::new(
            Stage::PluginLoad,
            ErrorCode::PLUGIN_DESCRIPTOR_INVALID,
            "plugin descriptor is null",
        ));
    }
    // SAFETY: non-null static descriptor per ABI contract.
    let info = validate_descriptor(unsafe { &*desc_ptr })?;
    Ok(LoadedPlugin { _library: library, info })
}

/// Plugin file extension per OS (Q21).
pub fn plugin_extension() -> &'static str {
    if cfg!(target_os = "windows") {
        "dll"
    } else if cfg!(target_os = "macos") {
        "dylib"
    } else {
        "so"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;

    #[test]
    fn abi_mismatch_rejected_with_stage_and_code() {
        let err = check_abi_version(999).unwrap_err();
        assert_eq!(err.stage, Stage::PluginLoad);
        assert_eq!(err.code, ErrorCode::PLUGIN_ABI_MISMATCH);
        assert!(check_abi_version(RF_PLUGIN_ABI_VERSION).is_ok());
    }

    #[test]
    fn descriptor_validation() {
        let name = CString::new("MockPlugin").unwrap();
        let cap = CString::new(
            serde_json::to_string(&Capability::default()).unwrap(),
        )
        .unwrap();
        let desc = RfPluginDescriptor {
            abi_version: RF_PLUGIN_ABI_VERSION,
            name: name.as_ptr(),
            capability_json: cap.as_ptr(),
        };
        let info = validate_descriptor(&desc).unwrap();
        assert_eq!(info.name, "MockPlugin");

        let bad = RfPluginDescriptor { abi_version: 42, ..desc };
        assert_eq!(
            validate_descriptor(&bad).unwrap_err().code,
            ErrorCode::PLUGIN_ABI_MISMATCH
        );
    }

    #[test]
    fn missing_plugin_file_error() {
        let err = load_plugin(Path::new("/nonexistent/plugin.so")).err().unwrap();
        assert_eq!(err.stage, Stage::PluginLoad);
        assert_eq!(err.code, ErrorCode::PLUGIN_NOT_FOUND);
    }
}
