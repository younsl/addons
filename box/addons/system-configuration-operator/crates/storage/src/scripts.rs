pub const MEASURE_ROOT_FS: &str = include_str!("../scripts/measure-rootfs.sh");

pub const RESIZE_ROOT_FS: &str = include_str!("../scripts/resize-rootfs.sh");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_are_embedded() {
        assert!(MEASURE_ROOT_FS.contains("df --output=pcent /"));
        assert!(RESIZE_ROOT_FS.contains("growpart"));
        assert!(RESIZE_ROOT_FS.contains("xfs_growfs"));
    }
}
