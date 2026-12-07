//! Current-user proxy and Windows WLAN operations; no elevated commands.
use shell_core::{
    error::{ErrorCode, PortError},
    ports::{
        ConnectionKind, NetworkBackend, NetworkStatusView, PortResult, ProxyConfigView,
        WifiNetworkView,
    },
};
use std::{collections::BTreeMap, ffi::c_void, ptr};
use windows::{
    core::{GUID, PCWSTR, PWSTR},
    Win32::{
        Foundation::HANDLE,
        NetworkManagement::{
            IpHelper::{
                GetAdaptersAddresses, GAA_FLAG_INCLUDE_GATEWAYS, IF_TYPE_ETHERNET_CSMACD,
                IF_TYPE_IEEE80211, IP_ADAPTER_ADDRESSES_LH,
            },
            Ndis::IfOperStatusUp,
            WiFi::*,
        },
        Networking::{
            NetworkListManager::{INetworkListManager, NetworkListManager},
            WinInet::{
                InternetSetOptionW, INTERNET_OPTION_REFRESH, INTERNET_OPTION_SETTINGS_CHANGED,
            },
        },
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
        },
    },
};
use winreg::{
    enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE},
    RegKey,
};

const INTERNET_SETTINGS: &str = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";
fn err(message: &'static str) -> PortError {
    PortError::new(ErrorCode::Io, message, true)
}
fn invalid(message: &'static str) -> PortError {
    PortError::new(ErrorCode::InvalidArgument, message, false)
}
fn check(code: u32, message: &'static str) -> PortResult<()> {
    if code == 0 {
        Ok(())
    } else {
        Err(err(message))
    }
}
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}
fn wide_array(s: &[u16]) -> String {
    String::from_utf16_lossy(&s[..s.iter().position(|v| *v == 0).unwrap_or(s.len())])
}
fn ssid(value: &DOT11_SSID) -> Option<String> {
    let len = usize::try_from(value.uSSIDLength)
        .ok()
        .filter(|len| *len > 0 && *len <= 32)?;
    std::str::from_utf8(&value.ucSSID[..len])
        .ok()
        .map(str::to_string)
}
fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}
fn valid_xml_text(s: &str) -> bool {
    !s.chars()
        .any(|c| c == '\0' || (c.is_control() && !matches!(c, '\t' | '\n' | '\r')))
}
fn profile_xml(name: &str, password: Option<&str>, secured: bool) -> PortResult<String> {
    if name.is_empty() || name.len() > 32 || !valid_xml_text(name) {
        return Err(invalid("Invalid Wi-Fi SSID"));
    }
    let security = if secured {
        let password = password.ok_or_else(|| invalid("Wi-Fi password is required"))?;
        if !valid_xml_text(password)
            || !((8..=63).contains(&password.len())
                || (password.len() == 64 && password.bytes().all(|b| b.is_ascii_hexdigit())))
        {
            return Err(invalid("Invalid Wi-Fi password"));
        }
        let key_type = if password.len() == 64 {
            "networkKey"
        } else {
            "passPhrase"
        };
        format!("<security><authEncryption><authentication>WPA2PSK</authentication><encryption>AES</encryption><useOneX>false</useOneX></authEncryption><sharedKey><keyType>{key_type}</keyType><protected>false</protected><keyMaterial>{}</keyMaterial></sharedKey></security>", escape(password))
    } else {
        "<security><authEncryption><authentication>open</authentication><encryption>none</encryption><useOneX>false</useOneX></authEncryption></security>".into()
    };
    let name = escape(name);
    Ok(format!("<?xml version=\"1.0\"?><WLANProfile xmlns=\"http://www.microsoft.com/networking/WLAN/profile/v1\"><name>{name}</name><SSIDConfig><SSID><name>{name}</name></SSID></SSIDConfig><connectionType>ESS</connectionType><connectionMode>manual</connectionMode><MSM>{security}</MSM></WLANProfile>"))
}
fn merge_network(map: &mut BTreeMap<String, WifiNetworkView>, value: WifiNetworkView) {
    map.entry(value.ssid.clone())
        .and_modify(|old| {
            old.signal_percent = old.signal_percent.max(value.signal_percent);
            old.secured |= value.secured;
            old.connected |= value.connected;
            old.saved |= value.saved;
        })
        .or_insert(value);
}
struct Client(HANDLE);
impl Client {
    fn open() -> PortResult<Option<Self>> {
        let mut version = 0;
        let mut handle = HANDLE::default();
        let code = unsafe { WlanOpenHandle(2, None, &mut version, &mut handle) };
        if code == 1062 {
            return Ok(None);
        }
        check(code, "Cannot open Wi-Fi service")?;
        Ok(Some(Self(handle)))
    }
    fn interfaces(&self) -> PortResult<Vec<WLAN_INTERFACE_INFO>> {
        let mut ptr: *mut WLAN_INTERFACE_INFO_LIST = ptr::null_mut();
        check(
            unsafe { WlanEnumInterfaces(self.0, None, &mut ptr) },
            "Cannot enumerate Wi-Fi adapters",
        )?;
        if ptr.is_null() {
            return Err(err("Invalid Wi-Fi adapter list"));
        }
        let list = unsafe { &*ptr };
        let count = list.dwNumberOfItems as usize;
        if count > 4096 {
            unsafe { WlanFreeMemory(ptr.cast()) };
            return Err(err("Wi-Fi adapter list too large"));
        }
        let result =
            unsafe { std::slice::from_raw_parts(list.InterfaceInfo.as_ptr(), count) }.to_vec();
        unsafe { WlanFreeMemory(ptr.cast()) };
        Ok(result)
    }
    fn networks(&self, guid: &GUID) -> PortResult<Vec<WLAN_AVAILABLE_NETWORK>> {
        let mut ptr: *mut WLAN_AVAILABLE_NETWORK_LIST = ptr::null_mut();
        check(
            unsafe {
                WlanGetAvailableNetworkList(
                    self.0,
                    guid,
                    WLAN_AVAILABLE_NETWORK_INCLUDE_ALL_MANUAL_HIDDEN_PROFILES,
                    None,
                    &mut ptr,
                )
            },
            "Cannot enumerate Wi-Fi networks",
        )?;
        if ptr.is_null() {
            return Err(err("Invalid Wi-Fi network list"));
        }
        let list = unsafe { &*ptr };
        let count = list.dwNumberOfItems as usize;
        if count > 4096 {
            unsafe { WlanFreeMemory(ptr.cast()) };
            return Err(err("Wi-Fi network list too large"));
        }
        let result = unsafe { std::slice::from_raw_parts(list.Network.as_ptr(), count) }.to_vec();
        unsafe { WlanFreeMemory(ptr.cast()) };
        Ok(result)
    }
    fn profiles(&self, guid: &GUID) -> PortResult<Vec<(String, String, bool)>> {
        let mut ptr: *mut WLAN_PROFILE_INFO_LIST = ptr::null_mut();
        check(
            unsafe { WlanGetProfileList(self.0, guid, None, &mut ptr) },
            "Cannot enumerate Wi-Fi profiles",
        )?;
        if ptr.is_null() {
            return Err(err("Invalid Wi-Fi profile list"));
        }
        let list = unsafe { &*ptr };
        let count = list.dwNumberOfItems as usize;
        if count > 4096 {
            unsafe { WlanFreeMemory(ptr.cast()) };
            return Err(err("Wi-Fi profile list too large"));
        }
        let profiles =
            unsafe { std::slice::from_raw_parts(list.ProfileInfo.as_ptr(), count) }.to_vec();
        unsafe { WlanFreeMemory(ptr.cast()) };
        let mut result = Vec::new();
        for profile in profiles {
            let name = wide_array(&profile.strProfileName);
            let n = wide(&name);
            let mut xml = PWSTR::null();
            check(
                unsafe {
                    WlanGetProfile(self.0, guid, PCWSTR(n.as_ptr()), None, &mut xml, None, None)
                },
                "Cannot read Wi-Fi profile",
            )?;
            if xml.is_null() {
                return Err(err("Invalid Wi-Fi profile"));
            }
            let text = unsafe { xml.to_string() }.map_err(|_| err("Invalid Wi-Fi profile"));
            unsafe { WlanFreeMemory(xml.0.cast()) };
            let text = text?;
            let Some((network, secured)) = shell_core::network::wifi_profile(&text) else {
                continue;
            };
            result.push((network, name, secured));
        }
        Ok(result)
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        unsafe { WlanCloseHandle(self.0, None) };
    }
}
fn online() -> PortResult<bool> {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED)
            .ok()
            .map_err(|_| err("Cannot initialize network status"))?;
        let value = (|| {
            let manager: INetworkListManager =
                CoCreateInstance(&NetworkListManager, None, CLSCTX_ALL)
                    .map_err(|_| err("Cannot query network status"))?;
            manager
                .IsConnectedToInternet()
                .map(|v| v.0 != 0)
                .map_err(|_| err("Cannot query network status"))
        })();
        CoUninitialize();
        value
    }
}
fn adapter() -> PortResult<Option<(ConnectionKind, String)>> {
    let mut len = 0u32;
    unsafe { GetAdaptersAddresses(0, GAA_FLAG_INCLUDE_GATEWAYS, None, None, &mut len) };
    if len == 0 || len > 4 * 1024 * 1024 {
        return Err(err("Cannot query network adapters"));
    }
    let mut buf = vec![0usize; (len as usize).div_ceil(std::mem::size_of::<usize>())];
    check(
        unsafe {
            GetAdaptersAddresses(
                0,
                GAA_FLAG_INCLUDE_GATEWAYS,
                None,
                Some(buf.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>()),
                &mut len,
            )
        },
        "Cannot query network adapters",
    )?;
    let mut p = buf.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
    let mut best = None;
    let mut n = 0;
    while !p.is_null() && n < 4096 {
        let item = unsafe { &*p };
        if item.OperStatus == IfOperStatusUp && !item.FirstGatewayAddress.is_null() {
            let kind = match item.IfType {
                IF_TYPE_ETHERNET_CSMACD => ConnectionKind::Ethernet,
                IF_TYPE_IEEE80211 => ConnectionKind::Wifi,
                _ => ConnectionKind::Other,
            };
            let name = unsafe { item.FriendlyName.to_string() }
                .map_err(|_| err("Invalid network adapter name"))?;
            let metric = item.Ipv4Metric.min(item.Ipv6Metric);
            if best.as_ref().is_none_or(|(old, _, _)| metric < *old) {
                best = Some((metric, kind, name));
            }
        }
        p = item.Next;
        n += 1;
    }
    Ok(best.map(|(_, kind, name)| (kind, name)))
}
fn proxy() -> PortResult<ProxyConfigView> {
    let key = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(INTERNET_SETTINGS)
        .map_err(|_| err("Cannot read proxy settings"))?;
    let enabled = match key.get_value::<u32, _>("ProxyEnable") {
        Ok(value) => value != 0,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(_) => return Err(err("Cannot read proxy setting")),
    };
    let server = match key.get_value::<String, _>("ProxyServer") {
        Ok(value) => Some(value).filter(|s| !s.is_empty()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => return Err(err("Cannot read proxy server")),
    };
    Ok(ProxyConfigView { enabled, server })
}
pub struct WinNetworkBackend;
unsafe extern "system" fn scan_notification(data: *mut L2_NOTIFICATION_DATA, context: *mut c_void) {
    if data.is_null() || context.is_null() {
        return;
    }
    let data = unsafe { &*data };
    if data.NotificationSource == WLAN_NOTIFICATION_SOURCE_ACM
        && (data.NotificationCode == wlan_notification_acm_scan_complete.0 as u32
            || data.NotificationCode == wlan_notification_acm_scan_fail.0 as u32)
    {
        let sender = unsafe { &*(context.cast::<std::sync::mpsc::Sender<(GUID, bool)>>()) };
        let _ = sender.send((
            data.InterfaceGuid,
            data.NotificationCode == wlan_notification_acm_scan_complete.0 as u32,
        ));
    }
}
impl NetworkBackend for WinNetworkBackend {
    fn status(&self) -> PortResult<NetworkStatusView> {
        let online = online()?;
        let adapter = adapter()?;
        let mut networks = BTreeMap::new();
        let mut active = None;
        let client = Client::open()?;
        let interfaces = match &client {
            Some(c) => c.interfaces()?,
            None => vec![],
        };
        if let Some(c) = &client {
            for iface in &interfaces {
                for (ssid, _, secured) in c.profiles(&iface.InterfaceGuid)? {
                    merge_network(
                        &mut networks,
                        WifiNetworkView {
                            ssid,
                            signal_percent: 0,
                            secured,
                            connected: false,
                            saved: true,
                        },
                    );
                }
                for network in c.networks(&iface.InterfaceGuid)? {
                    if let Some(ssid) = ssid(&network.dot11Ssid) {
                        let connected = network.dwFlags & WLAN_AVAILABLE_NETWORK_CONNECTED != 0;
                        if connected {
                            active = Some(ssid.clone());
                        }
                        merge_network(
                            &mut networks,
                            WifiNetworkView {
                                ssid,
                                signal_percent: network.wlanSignalQuality.min(100),
                                secured: network.bSecurityEnabled.as_bool(),
                                connected,
                                saved: network.dwFlags & WLAN_AVAILABLE_NETWORK_HAS_PROFILE != 0,
                            },
                        );
                    }
                }
            }
        }
        Ok(NetworkStatusView {
            online,
            connection_kind: adapter.as_ref().map_or(ConnectionKind::Offline, |v| v.0),
            active_adapter: adapter.map(|v| v.1),
            active_wifi_ssid: active,
            wifi_available: !interfaces.is_empty(),
            wifi_networks: networks.into_values().collect(),
            proxy: proxy()?,
        })
    }
    fn scan_wifi(&self) -> PortResult<NetworkStatusView> {
        if let Some(client) = Client::open()? {
            let interfaces = client.interfaces()?;
            let (sender, receiver) = std::sync::mpsc::channel::<(GUID, bool)>();
            check(
                unsafe {
                    WlanRegisterNotification(
                        client.0,
                        WLAN_NOTIFICATION_SOURCE_ACM,
                        false,
                        Some(scan_notification),
                        Some((&sender as *const std::sync::mpsc::Sender<(GUID, bool)>).cast()),
                        None,
                        None,
                    )
                },
                "Cannot observe Wi-Fi scan",
            )?;
            let scan_result = (|| {
                for iface in &interfaces {
                    check(
                        unsafe { WlanScan(client.0, &iface.InterfaceGuid, None, None, None) },
                        "Cannot scan Wi-Fi",
                    )?;
                }
                let mut pending: Vec<_> = interfaces.iter().map(|v| v.InterfaceGuid).collect();
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(12);
                while !pending.is_empty() {
                    let remaining = deadline.saturating_duration_since(std::time::Instant::now());
                    let (guid, success) = receiver
                        .recv_timeout(remaining)
                        .map_err(|_| err("Wi-Fi scan timed out"))?;
                    if let Some(index) = pending.iter().position(|v| *v == guid) {
                        if !success {
                            return Err(err("Wi-Fi scan failed"));
                        }
                        pending.swap_remove(index);
                    }
                }
                Ok(())
            })();
            // Unregister before the callback context goes out of scope.
            let unregister = unsafe {
                WlanRegisterNotification(
                    client.0,
                    WLAN_NOTIFICATION_SOURCE_NONE,
                    false,
                    None,
                    None,
                    None,
                    None,
                )
            };
            drop(client);
            check(unregister, "Cannot stop Wi-Fi scan observation")?;
            scan_result?;
        }
        self.status()
    }
    fn connect_wifi(
        &self,
        ssid_name: &str,
        password: Option<&str>,
    ) -> PortResult<NetworkStatusView> {
        if ssid_name.is_empty() || ssid_name.len() > 32 || !valid_xml_text(ssid_name) {
            return Err(invalid("Invalid Wi-Fi SSID"));
        }
        let client = Client::open()?.ok_or_else(|| err("Wi-Fi service unavailable"))?;
        let interfaces = client.interfaces()?;
        for iface in interfaces {
            let profiles = client.profiles(&iface.InterfaceGuid)?;
            let available = client.networks(&iface.InterfaceGuid)?;
            let found = available
                .iter()
                .find(|n| ssid(&n.dot11Ssid).as_deref() == Some(ssid_name));
            let existing = profiles.iter().find(|(ssid, _, _)| ssid == ssid_name);
            if found.is_none() && existing.is_none() {
                continue;
            }
            let profile_name = if let Some(profile) = existing.filter(|_| password.is_none()) {
                profile.1.clone()
            } else {
                let secured = found.is_none_or(|n| n.bSecurityEnabled.as_bool());
                let xml = profile_xml(ssid_name, password, secured)?;
                let encoded = wide(&xml);
                let mut reason = 0;
                check(
                    unsafe {
                        WlanSetProfile(
                            client.0,
                            &iface.InterfaceGuid,
                            WLAN_PROFILE_USER,
                            PCWSTR(encoded.as_ptr()),
                            PCWSTR::null(),
                            true,
                            None,
                            &mut reason,
                        )
                    },
                    "Cannot save Wi-Fi profile",
                )?;
                ssid_name.to_owned()
            };
            let encoded = wide(&profile_name);
            let params = WLAN_CONNECTION_PARAMETERS {
                wlanConnectionMode: wlan_connection_mode_profile,
                strProfile: PCWSTR(encoded.as_ptr()),
                dot11BssType: dot11_BSS_type_infrastructure,
                ..Default::default()
            };
            check(
                unsafe { WlanConnect(client.0, &iface.InterfaceGuid, &params, None) },
                "Cannot connect Wi-Fi",
            )?;
            return self.status();
        }
        Err(invalid("Wi-Fi network unavailable"))
    }
    fn disconnect_wifi(&self) -> PortResult<NetworkStatusView> {
        if let Some(client) = Client::open()? {
            for iface in client.interfaces()? {
                if iface.isState == wlan_interface_state_connected {
                    check(
                        unsafe { WlanDisconnect(client.0, &iface.InterfaceGuid, None) },
                        "Cannot disconnect Wi-Fi",
                    )?;
                }
            }
        }
        self.status()
    }
    fn set_proxy(&self, enabled: bool, server: Option<&str>) -> PortResult<NetworkStatusView> {
        if server.is_some_and(|s| s.trim().is_empty() || s.len() > 2048 || !valid_xml_text(s)) {
            return Err(invalid("Invalid proxy server"));
        }
        if enabled && server.is_none() && proxy()?.server.is_none() {
            return Err(invalid("Proxy server is required"));
        }
        let key = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags(INTERNET_SETTINGS, KEY_READ | KEY_WRITE)
            .map_err(|_| err("Cannot write proxy settings"))?;
        if let Some(server) = server {
            key.set_value("ProxyServer", &server)
                .map_err(|_| err("Cannot write proxy server"))?;
        }
        key.set_value("ProxyEnable", &u32::from(enabled))
            .map_err(|_| err("Cannot write proxy setting"))?;
        unsafe {
            InternetSetOptionW(
                None,
                INTERNET_OPTION_SETTINGS_CHANGED,
                None::<*const c_void>,
                0,
            )
            .map_err(|_| err("Cannot apply proxy settings"))?;
            InternetSetOptionW(None, INTERNET_OPTION_REFRESH, None::<*const c_void>, 0)
                .map_err(|_| err("Cannot refresh proxy settings"))?;
        }
        self.status()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn escapes_profile_and_deduplicates_networks() {
        let xml = profile_xml("A<&\"", Some("a<&\"12345"), true).unwrap();
        assert!(xml.contains("<keyMaterial>a&lt;&amp;&quot;12345</keyMaterial>"));
        assert_eq!(
            shell_core::network::wifi_profile(&xml),
            Some(("A<&\"".into(), true))
        );
        assert!(profile_xml("wifi", Some("short"), true).is_err());
        let mut map = BTreeMap::new();
        merge_network(
            &mut map,
            WifiNetworkView {
                ssid: "wifi".into(),
                signal_percent: 20,
                secured: true,
                connected: false,
                saved: false,
            },
        );
        merge_network(
            &mut map,
            WifiNetworkView {
                ssid: "wifi".into(),
                signal_percent: 70,
                secured: true,
                connected: true,
                saved: true,
            },
        );
        assert_eq!(map.len(), 1);
        assert_eq!(map["wifi"].signal_percent, 70);
        assert!(map["wifi"].connected && map["wifi"].saved);
    }
}
