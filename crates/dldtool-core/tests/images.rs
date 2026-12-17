use dldtool_core::*;
fn legacy(addr: Option<u32>, security: bool) -> LegacyImage {
    LegacyImage {
        file: "image.bin".into(),
        addr,
        security,
        chip: None,
        default_magic: true,
        auto_magic: None,
        remap: None,
        remap_both: false,
    }
}
#[test]
fn implicit_address_is_metadata_but_explicit_images_are_raw() {
    let mut bytes = vec![1, 2, 3, 4, 5, 6, 7, 8];
    bytes.extend(0x10040000u32.to_le_bytes());
    let implicit = legacy(None, false).prepare(bytes.clone()).unwrap();
    assert_eq!(implicit.addr, 0x10040000);
    assert_eq!(implicit.data, [1, 2, 3, 4, 5, 6, 7, 8]);
    assert!(implicit.magic.is_empty());
    let explicit = legacy(Some(0x10040000), false)
        .prepare(bytes.clone())
        .unwrap();
    assert_eq!(explicit.data, bytes);
    for size in 0..=4 {
        assert!(legacy(None, false).prepare(vec![0; size]).is_err());
    }
    let mut overflow = vec![0; 8];
    overflow.extend(u32::MAX.to_le_bytes());
    assert!(legacy(None, false).prepare(overflow).is_err());
}
#[test]
fn default_magic_base_masks_and_explicit_policy_are_distinct() {
    for (addr, security, expected) in [
        (0x10000000, false, true),
        (0x10040000, false, false),
        (0x100000, true, true),
        (0x100000, false, false),
        (0x100004, true, false),
    ] {
        let mut options = legacy(Some(addr), security);
        let prepared = options.prepare(vec![0; 8]).unwrap();
        assert_eq!(!prepared.magic.is_empty(), expected);
        if expected {
            assert_eq!(
                prepared.magic,
                [MagicWrite {
                    addr,
                    value: BOOT_MAGIC_NUMBER
                }]
            );
            assert_eq!(&prepared.masked_data().unwrap()[..4], &[0xFF; 4]);
        }
        options.default_magic = false;
        assert!(options.prepare(vec![0; 8]).unwrap().magic.is_empty());
        options.auto_magic = Some(0x12345678);
        assert_eq!(
            options.prepare(vec![0; 8]).unwrap().magic,
            [MagicWrite {
                addr,
                value: 0x12345678
            }]
        );
    }
    let mut options = legacy(Some(0x10000000), false);
    options.auto_magic = Some(0x1234);
    assert_eq!(
        options.prepare(vec![0; 8]).unwrap().magic[0].value,
        BOOT_MAGIC_NUMBER
    );
}
#[test]
fn magic_and_remap_must_fit_the_complete_image() {
    assert!(legacy(Some(0x10000000), false).prepare(vec![0; 3]).is_err());
    let mut image = legacy(Some(0x1004), false).prepare(vec![0; 8]).unwrap();
    image.magic = vec![MagicWrite {
        addr: 0x100A,
        value: 1,
    }];
    assert!(image.validate().is_err());
    image.magic = vec![
        MagicWrite {
            addr: 0x1004,
            value: 1,
        },
        MagicWrite {
            addr: 0x1006,
            value: 2,
        },
    ];
    assert!(image.validate().is_err());
    let mut options = legacy(Some(0xFFFFF000), false);
    options.remap = Some(0x1000);
    assert!(options.prepare(vec![0; 8]).is_err());
}
