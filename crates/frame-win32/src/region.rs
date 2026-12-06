/// 目标客户端的 Unity 设置位置，官服和 B 服共用一组设置。
#[derive(Clone, Copy, Debug)]
pub enum Region {
    China,
    Taiwan,
    Japan,
    Korea,
    Global,
}

impl Region {
    pub(crate) fn prefs(self) -> &'static str {
        match self {
            Self::China => r"Software\HyperGryph\Arknights",
            Self::Taiwan => r"Software\Gryphline\Arknights_TC",
            Self::Japan => r"Software\Yostar\Arknights_JP",
            Self::Korea => r"Software\Yostar\Arknights_KR",
            Self::Global => r"Software\Yostar\Arknights_EN",
        }
    }
}
