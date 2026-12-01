//! A bind mount can expose only a subdirectory, so none of the mount's visible
//! ancestors has the worktree root's file identity.

use std::{
    ffi::OsString,
    fs, io,
    os::unix::ffi::OsStringExt,
    path::{Path, PathBuf},
};

pub(super) struct LinuxMounts {
    entries: Vec<Mount>,
}

struct Mount {
    device: Vec<u8>,
    root: PathBuf,
    point: PathBuf,
}

impl LinuxMounts {
    pub(super) fn read() -> io::Result<Self> {
        let file = fs::read("/proc/self/mountinfo")?;
        let entries = file
            .split(|&byte| byte == b'\n')
            .filter(|line| !line.is_empty())
            .map(Mount::read)
            .collect::<io::Result<Vec<_>>>()?;
        Ok(Self { entries })
    }

    pub(super) fn aliases_inside(&self, folder: &Path, checkout: &Path) -> bool {
        let checkout_positions = self.positions(checkout);
        folder.ancestors().any(|ancestor| {
            self.positions(ancestor)
                .into_iter()
                .any(|(device, actual)| {
                    checkout_positions
                        .iter()
                        .any(|(source, root)| device == *source && actual.starts_with(root))
                })
        })
    }

    fn positions(&self, path: &Path) -> Vec<(&[u8], PathBuf)> {
        let containing = self
            .entries
            .iter()
            .filter(|entry| path.starts_with(&entry.point));
        let Some(depth) = containing
            .clone()
            .map(|entry| entry.point.components().count())
            .max()
        else {
            return Vec::new();
        };
        // Considering all mounts at the visible top depth is conservative when
        // more than one mount is stacked at the same pathname.
        containing
            .filter(|entry| entry.point.components().count() == depth)
            .filter_map(|entry| {
                let suffix = path.strip_prefix(&entry.point).ok()?;
                Some((entry.device.as_slice(), entry.root.join(suffix)))
            })
            .collect()
    }
}

impl Mount {
    fn read(line: &[u8]) -> io::Result<Self> {
        let invalid = || {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "could not read worktree mount ancestry",
            )
        };
        let mut fields = line.split(|&byte| byte == b' ').skip(2);
        let device = fields
            .next()
            .filter(|device| device.contains(&b':'))
            .ok_or_else(invalid)?;
        let root = decode_path(fields.next().ok_or_else(invalid)?).ok_or_else(invalid)?;
        let point = decode_path(fields.next().ok_or_else(invalid)?).ok_or_else(invalid)?;
        Ok(Self {
            device: device.to_vec(),
            root,
            point,
        })
    }
}

fn decode_path(mut encoded: &[u8]) -> Option<PathBuf> {
    let mut path = Vec::with_capacity(encoded.len());
    while let Some((&first, remaining)) = encoded.split_first() {
        if first != b'\\' {
            path.push(first);
            encoded = remaining;
            continue;
        }
        let (escape, rest) = remaining.split_at_checked(3)?;
        let decoded = match escape {
            b"040" => b' ',
            b"011" => b'\t',
            b"012" => b'\n',
            b"134" => b'\\',
            _ => return None,
        };
        path.push(decoded);
        encoded = rest;
    }
    Some(OsString::from_vec(path).into())
}
