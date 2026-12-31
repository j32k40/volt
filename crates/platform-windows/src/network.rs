//! Adresses de cet ordinateur sur ses réseaux. Rien n'est envoyé.

use crate::Result;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use windows::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, WIN32_ERROR};
use windows::Win32::NetworkManagement::IpHelper::{
    GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, GetAdaptersAddresses,
    IP_ADAPTER_ADDRESSES_LH,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::{
    AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_IN, SOCKADDR_IN6,
};

/// Nom de chaque carte réseau active, et l'une de ses adresses.
pub fn addresses() -> Result<Vec<(String, IpAddr)>> {
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut size = 16_384u32;
    let mut memory: Vec<u64>;
    loop {
        memory = vec![0; (size as usize).div_ceil(8)];
        // SAFETY: `memory` a la taille annoncée et l'alignement requis.
        let status = unsafe {
            GetAdaptersAddresses(
                u32::from(AF_UNSPEC.0),
                flags,
                None,
                Some(memory.as_mut_ptr().cast()),
                &mut size,
            )
        };
        match WIN32_ERROR(status) {
            ERROR_BUFFER_OVERFLOW if size < 1 << 20 => {}
            other => {
                other.ok()?;
                break;
            }
        }
    }
    let mut out = Vec::new();
    // SAFETY: Windows a rempli `memory` d'une liste chaînée dont chaque maillon, chaque nom et
    // chaque adresse se trouvent dans ce même bloc, qui vit jusqu'à la fin de la fonction. La
    // famille dit de quel type est l'adresse.
    unsafe {
        let mut adapter: *const IP_ADAPTER_ADDRESSES_LH = memory.as_ptr().cast();
        while let Some(card) = adapter.as_ref() {
            adapter = card.Next;
            if card.OperStatus != IfOperStatusUp {
                continue;
            }
            let name = String::from_utf16_lossy(card.FriendlyName.as_wide());
            let mut next = card.FirstUnicastAddress;
            while let Some(entry) = next.as_ref() {
                next = entry.Next;
                let Some(address) = entry.Address.lpSockaddr.as_ref() else {
                    continue;
                };
                let ip: IpAddr = match address.sa_family {
                    AF_INET => {
                        let a = &*entry.Address.lpSockaddr.cast::<SOCKADDR_IN>();
                        Ipv4Addr::from(a.sin_addr.S_un.S_addr.to_ne_bytes()).into()
                    }
                    AF_INET6 => {
                        let a = &*entry.Address.lpSockaddr.cast::<SOCKADDR_IN6>();
                        Ipv6Addr::from(a.sin6_addr.u.Byte).into()
                    }
                    _ => continue,
                };
                if !ip.is_loopback() {
                    out.push((name.clone(), ip));
                }
            }
        }
    }
    // IPv4 d'abord : c'est l'adresse que l'on cherche le plus souvent.
    out.sort_by_key(|(_, ip)| ip.is_ipv6());
    Ok(out)
}
