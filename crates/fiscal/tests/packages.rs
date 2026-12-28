//! The packages in the binary, and what makes one be refused.

use std::sync::LazyLock;

use common::{Currency, Money};
use fiscal::{FiscalError, Package, PackageError, package, packages};
use proptest::prelude::*;
use time::{Date, macros::date};

const DAY: Date = date!(2026 - 06 - 30);
/// The package with the UVT alone.
static TEXT: LazyLock<&str> = LazyLock::new(|| {
    let whole = include_str!("../packages/co/2026/1.toml");
    let second = whole.match_indices("[[").nth(1).expect("another").0;
    &whole[..second]
});

fn pesos(amount: i64) -> Money {
    Money::new(amount * 100, Currency::COP)
}

/// A package whose UVT is another.
fn with_uvt(value: u32) -> Package {
    toml::from_str(&TEXT.replace("52374", &value.to_string())).expect("a package")
}

fn refused(from: &str, to: &str) -> PackageError {
    assert!(TEXT.contains(from), "{from}");
    let package: Package = toml::from_str(&TEXT.replace(from, to)).expect("a package");
    package.check().expect_err(to)
}

#[test]
fn a_parameter_is_given_with_its_norm_and_only_for_its_days() {
    let co = package("co-2026").expect("the package");
    for day in [date!(2026 - 01 - 01), DAY, date!(2026 - 12 - 31)] {
        let uvt = co.parameter("uvt", day).expect("the UVT");
        assert_eq!(uvt.source.norm, "Resolución DIAN 000238 de 2025");
    }
    for on in [date!(2025 - 12 - 31), date!(2027 - 01 - 01)] {
        let missing = FiscalError::NotInForce {
            package: "co-2026".to_owned(),
            name: "uvt".to_owned(),
            on,
        };
        assert_eq!(co.parameter("uvt", on), Err(missing));
        assert!(co.uvt(1, on).is_err());
    }
    assert!(matches!(
        co.parameter("minimum", DAY),
        Err(FiscalError::UnknownParameter { .. })
    ));
    assert_eq!(
        package("co-2028"),
        Err(FiscalError::UnknownPackage("co-2028".to_owned()))
    );
}

#[test]
fn uvt_are_rounded_as_article_868_orders() {
    let co = package("co-2026").expect("the package");
    // 73,323,600 exactly.
    assert_eq!(co.uvt(1_400, DAY), Ok(pesos(73_324_000)));
    assert_eq!(co.uvt(1, DAY), Ok(pesos(52_000)));
    assert_eq!(co.uvt(0, DAY), Ok(pesos(0)));
    for (exact, rounded) in [
        (99, 99),
        (100, 100),
        (101, 100),
        (149, 100),
        (150, 200),
        (9_949, 9_900),
        (10_000, 10_000),
        (10_001, 10_000),
        (10_499, 10_000),
        (10_500, 11_000),
    ] {
        assert_eq!(with_uvt(exact).uvt(1, DAY), Ok(pesos(rounded)), "{exact}");
    }
    assert_eq!(
        with_uvt(u32::MAX).uvt(u32::MAX, DAY),
        Err(FiscalError::Overflow)
    );
}

proptest! {
    #[test]
    fn more_uvt_are_never_fewer_pesos(a in 0..10_000_000_u32, more in 0..1_000_u32, uvt in 1..100_000_u32) {
        let package = with_uvt(uvt);
        prop_assert!(package.uvt(a, DAY).expect("pesos").amount_minor() <= package.uvt(a + more, DAY).expect("pesos").amount_minor());
    }
}

/// Computed apart, from the TOML and without this crate. Once a receipt has been
/// signed with a revision, its hash never changes again.
#[test]
fn the_hash_is_the_published_one() {
    let hashes: Vec<_> = packages()
        .iter()
        .map(|package| {
            let hash = package.hash().map(|byte| format!("{byte:02x}")).concat();
            (package.id.as_str(), package.revision, hash)
        })
        .collect();
    assert_eq!(
        hashes,
        [
            (
                "co-2026",
                1,
                "2a7a06827f9fd32ae9e34821c690b9ad2d0a19526b599f51ac1afb3f14449e37".to_owned()
            ),
            (
                "co-2027",
                1,
                "4b65173cd37676b090ab3ea5a6ce1d3d9ed612af92fa50f22c7ed9a0efdbf61d".to_owned()
            )
        ]
    );
}

#[test]
fn a_malformed_package_is_refused() {
    let uvt = || "uvt".to_owned();
    for (from, to, error) in [
        ("52374", "0", PackageError::Zero(uvt())),
        (
            "\"2026-12-31\"",
            "\"2025-12-31\"",
            PackageError::Backwards(uvt()),
        ),
        ("\"art. 1\"", "\" \"", PackageError::NoSource(uvt())),
        (
            "\"Resolución DIAN 000238 de 2025\"",
            "\"\"",
            PackageError::NoSource(uvt()),
        ),
        ("pesos = 52374", "uvt = 0", PackageError::Zero(uvt())),
        ("https://", "", PackageError::NoSource(uvt())),
        (
            "\"2026-12-31\"",
            "\"2027-12-31\"",
            PackageError::Days(uvt()),
        ),
        (
            "\"2026-12-31\"",
            "\"2026-12-13\"",
            PackageError::Days(uvt()),
        ),
        (
            "\"2026-01-01\"",
            "\"2025-01-01\"",
            PackageError::Days(uvt()),
        ),
        (
            "\"2025-12-17\"",
            "\"2026-12-28\"",
            PackageError::ReadTooEarly(uvt()),
        ),
        (
            "tax_year = 2026",
            "tax_year = 2027",
            PackageError::Id {
                id: "co-2026".to_owned(),
                tax_year: 2027,
            },
        ),
    ] {
        assert_eq!(refused(from, to), error);
    }

    for (value, error) in [
        ("minimum_wages = 0", PackageError::Zero(uvt())),
        ("rate = 0", PackageError::Zero(uvt())),
        ("rate = 1000001", PackageError::MoreThanWhole(uvt())),
        ("by_activity = { A = 1 }", PackageError::NoRest(uvt())),
        ("by_activity = { rest = 0 }", PackageError::Zero(uvt())),
        (
            "by_activity = { A = 1000001, rest = 1 }",
            PackageError::MoreThanWhole(uvt()),
        ),
        ("brackets = []", PackageError::Zero(uvt())),
        (
            "brackets = [{ minimum_wages = 4, inclusive = true, rate = 0 }]",
            PackageError::Zero(uvt()),
        ),
        (
            "brackets = [{ minimum_wages = 4, inclusive = true, rate = 1 }, { minimum_wages = 4, inclusive = false, rate = 2 }]",
            PackageError::Unordered(uvt()),
        ),
    ] {
        assert_eq!(refused("pesos = 52374", value), error);
    }

    let mut twice: Package = toml::from_str(&TEXT).expect("a package");
    let values = twice.parameters.get_mut("uvt").expect("the UVT");
    values.push(values[0].clone());
    values[0].to = date!(2026 - 03 - 31);
    for (from, checked) in [
        (date!(2026 - 03 - 31), Err(PackageError::Days(uvt()))),
        (date!(2026 - 04 - 01), Ok(())),
        (date!(2026 - 04 - 02), Err(PackageError::Days(uvt()))),
    ] {
        twice.parameters.get_mut("uvt").expect("the UVT")[1].from = from;
        assert_eq!(twice.check(), checked, "{from}");
    }
    let changed = |day| twice.parameter("uvt", day).expect("the UVT").from;
    assert_eq!(changed(date!(2026 - 03 - 31)), date!(2026 - 01 - 01));
    assert_eq!(changed(date!(2026 - 04 - 02)), date!(2026 - 04 - 02));
    twice.parameters.insert(uvt(), Vec::new());
    assert_eq!(twice.check(), Err(PackageError::NoValues(uvt())));
    twice.parameters.clear();
    assert_eq!(twice.check(), Err(PackageError::Empty));

    for (from, to) in [
        ("consulted = \"2026-12-27\"", ""),
        ("to = \"2026-12-31\"", ""),
        ("article", "articulo"),
        ("52374", "52374.5"),
        ("{ pesos", "{ dollars"),
    ] {
        assert!(
            toml::from_str::<Package>(&TEXT.replace(from, to)).is_err(),
            "{to}"
        );
    }
}
