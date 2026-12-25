use minik_abi::{FileStat, Identity, INVALID, PERMISSION};

pub const ROOT: Identity = Identity { uid: 0, gid: 0 };

pub fn admin() -> Result<(), i64> {
    if crate::process::identity().uid == 0 && !crate::process::jailed() {
        Ok(())
    } else {
        Err(PERMISSION)
    }
}

pub fn mode(mode: u64) -> Result<(), i64> {
    if mode & !0o777 == 0 {
        Ok(())
    } else {
        Err(INVALID)
    }
}

pub fn check(stat: &FileStat, requested: u64) -> Result<(), i64> {
    let identity = crate::process::identity();
    if identity.uid == 0 {
        // Root bypasses DAC, except executing a file with no execute bits.
        return if requested & 1 != 0 && stat.kind == 0 && stat.mode & 0o111 == 0 {
            Err(PERMISSION)
        } else {
            Ok(())
        };
    }
    let shift = if identity.uid == stat.uid {
        6
    } else if identity.gid == stat.gid {
        3
    } else {
        0
    };
    if (stat.mode >> shift) & requested == requested {
        Ok(())
    } else {
        Err(PERMISSION)
    }
}

pub fn owner(stat: &FileStat) -> Result<(), i64> {
    let uid = crate::process::identity().uid;
    if uid == 0 || uid == stat.uid {
        Ok(())
    } else {
        Err(PERMISSION)
    }
}
