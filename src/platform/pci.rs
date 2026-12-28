//! Graphics adapters from sysfs, named with the system's pci.ids file.

use std::fs;

const PCI_IDS: &[&str] = &[
    "/usr/share/hwdata/pci.ids",
    "/usr/share/misc/pci.ids",
    "/usr/share/pci.ids",
];

pub fn gpus() -> Vec<String> {
    let mut found = Vec::new();
    let mut slots: Vec<_> = fs::read_dir("/sys/bus/pci/devices")
        .map(|rd| rd.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    slots.sort();
    for dev in slots {
        let read = |f: &str| {
            let s = fs::read_to_string(dev.join(f)).ok()?;
            u32::from_str_radix(s.trim().trim_start_matches("0x"), 16).ok()
        };
        // PCI base class 0x03 is "display controller".
        if read("class").map(|c| c >> 16) == Some(0x03) {
            if let (Some(v), Some(d)) = (read("vendor"), read("device")) {
                found.push((v, d));
            }
        }
    }
    if found.is_empty() {
        return Vec::new();
    }
    let ids = PCI_IDS
        .iter()
        .find_map(|p| fs::read(p).ok())
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default();
    found.into_iter().map(|(v, d)| describe(&ids, v, d)).collect()
}

fn describe(ids: &str, vendor: u32, device: u32) -> String {
    let (vendor_name, device_name) = lookup(ids, vendor, device);
    let vendor_name = match vendor {
        0x10de => "NVIDIA".into(),
        0x1002 => "AMD".into(),
        0x8086 => "Intel".into(),
        0x15ad => "VMware".into(),
        0x1234 => "QEMU".into(),
        0x1af4 | 0x1b36 => "Red Hat".into(),
        0x1a03 => "ASPEED".into(),
        0x102b => "Matrox".into(),
        0x1414 => "Microsoft".into(),
        _ => vendor_name.unwrap_or_else(|| format!("Vendor {vendor:04x}")),
    };
    let Some(name) = device_name else {
        return format!("{vendor_name} device {device:04x}");
    };
    // "AD102 [GeForce RTX 4090]": the marketing name is the part in brackets.
    let name = match (name.find('['), name.rfind(']')) {
        (Some(a), Some(b)) if a < b => name[a + 1..b].to_string(),
        _ => name,
    };
    if name.starts_with(&vendor_name) { name } else { format!("{vendor_name} {name}") }
}

fn lookup(ids: &str, vendor: u32, device: u32) -> (Option<String>, Option<String>) {
    let want_vendor = format!("{vendor:04x}  ");
    let want_device = format!("\t{device:04x}  ");
    let mut lines = ids.lines();
    let Some(vendor_name) = lines.find_map(|l| l.strip_prefix(&want_vendor)) else {
        return (None, None);
    };
    let device_name = lines
        .take_while(|l| l.starts_with(['\t', '#']) || l.is_empty())
        .find_map(|l| l.strip_prefix(&want_device));
    (Some(vendor_name.trim().into()), device_name.map(|d| d.trim().into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const IDS: &str = "# comment\n10de  NVIDIA Corporation\n\t2684  AD102 [GeForce RTX 4090]\n\t\t10de 16f3  sub\n8086  Intel Corporation\n\t3e92  CoffeeLake-S GT2 [UHD Graphics 630]\n1b36  Red Hat, Inc.\n\t0100  QXL paravirtual graphic card\n";

    #[test]
    fn names() {
        assert_eq!(describe(IDS, 0x10de, 0x2684), "NVIDIA GeForce RTX 4090");
        assert_eq!(describe(IDS, 0x8086, 0x3e92), "Intel UHD Graphics 630");
        assert_eq!(describe(IDS, 0x1b36, 0x0100), "Red Hat QXL paravirtual graphic card");
        assert_eq!(describe(IDS, 0x10de, 0x3e92), "NVIDIA device 3e92");
        assert_eq!(describe("", 0x9999, 0x1), "Vendor 9999 device 0001");
    }
}
