//! Faker-backed dynamic variables (`$random.name.lastName`, …), mapping
//! IntelliJ HTTP Client's Java-faker paths onto the `fake` crate.
//!
//! [`FAKER_METHODS`] is the single source of truth: [`crate::vars`]
//! resolves it at run time and [`crate::analyze`] offers it as editor
//! completions, so the two can never drift apart.

use fake::faker::address;
use fake::faker::boolean;
use fake::faker::color;
use fake::faker::company;
use fake::faker::internet;
use fake::faker::job;
use fake::faker::lorem;
use fake::faker::name;
use fake::faker::number;
use fake::faker::phone_number;
use fake::Fake;

/// One faker entry: `(path after "$random.", completion detail, generator)`.
pub type FakerMethod = (&'static str, &'static str, fn() -> String);

/// `(path after "$random.", detail shown in completions, generator)`.
///
/// Only parameterless Java-faker methods are listed, matching the
/// HTTP Client rule: *"classes … and those of their methods that do
/// not require any parameters"*. Paths keep IDEA's casing
/// (`ipV4Address`, `userAgentAny`, `ChuckNorris.fact`).
pub static FAKER_METHODS: &[FakerMethod] = &[
    // ---- name ----
    ("name.firstName", "random first name", || name::en::FirstName().fake()),
    ("name.lastName", "random last name", || name::en::LastName().fake()),
    ("name.fullName", "random full name", || name::en::Name().fake()),
    ("name.nameWithMiddle", "random full name with middle", || {
        format!(
            "{} {} {}",
            name::en::FirstName().fake::<String>(),
            name::en::FirstName().fake::<String>(),
            name::en::LastName().fake::<String>()
        )
    }),
    ("name.prefix", "name prefix (Mr., Dr.)", || name::en::Title().fake()),
    ("name.suffix", "name suffix (Jr., PhD)", || name::en::Suffix().fake()),
    (
        "name.username",
        "user name",
        || internet::en::Username().fake(),
    ),
    // ---- internet ----
    (
        "internet.emailAddress",
        "email address",
        || internet::en::FreeEmail().fake(),
    ),
    (
        "internet.safeEmailAddress",
        "example.org email address",
        || internet::en::SafeEmail().fake(),
    ),
    (
        "internet.freeEmail",
        "free-provider email address",
        || internet::en::FreeEmail().fake(),
    ),
    (
        "internet.userName",
        "user name",
        || internet::en::Username().fake(),
    ),
    (
        "internet.domainSuffix",
        "domain suffix (com, org)",
        || internet::en::DomainSuffix().fake(),
    ),
    (
        "internet.domainWord",
        "single domain-name word",
        || lorem::en::Word().fake(),
    ),
    (
        "internet.domainName",
        "domain name (word.tld)",
        || {
            format!(
                "{}.{}",
                lorem::en::Word().fake::<String>(),
                internet::en::DomainSuffix().fake::<String>()
            )
        }
    ),
    ("internet.ipAddress", "IP address", || {
        internet::en::IP().fake()
    }),
    ("internet.ipV4Address", "IPv4 address", || {
        internet::en::IPv4().fake()
    }),
    ("internet.ipV6Address", "IPv6 address", || {
        internet::en::IPv6().fake()
    }),
    ("internet.macAddress", "MAC address", || {
        internet::en::MACAddress().fake()
    }),
    (
        "internet.userAgent",
        "browser user agent",
        || internet::en::UserAgent().fake(),
    ),
    (
        "internet.userAgentAny",
        "browser user agent",
        || internet::en::UserAgent().fake(),
    ),
    ("internet.image", "image URL", || {
        fake::faker::picsum::en::Image().fake()
    }),
    // ---- address ----
    ("address.city", "city name", || address::en::CityName().fake()),
    (
        "address.cityPrefix",
        "city prefix (North, Lake)",
        || address::en::CityPrefix().fake(),
    ),
    (
        "address.citySuffix",
        "city suffix (ville, burgh)",
        || address::en::CitySuffix().fake(),
    ),
    (
        "address.streetName",
        "street name",
        || address::en::StreetName().fake(),
    ),
    (
        "address.streetSuffix",
        "street suffix (St, Ave)",
        || address::en::StreetSuffix().fake(),
    ),
    (
        "address.streetAddress",
        "street address",
        || {
            format!(
                "{} {}",
                address::en::BuildingNumber().fake::<String>(),
                address::en::StreetName().fake::<String>()
            )
        }
    ),
    (
        "address.buildingNumber",
        "building number",
        || address::en::BuildingNumber().fake(),
    ),
    (
        "address.secondaryAddress",
        "secondary address (Apt, Suite)",
        || address::en::SecondaryAddress().fake(),
    ),
    ("address.zipCode", "ZIP / postal code", || {
        address::en::ZipCode().fake()
    }),
    ("address.country", "country name", || {
        address::en::CountryName().fake()
    }),
    ("address.countryCode", "ISO country code", || {
        address::en::CountryCode().fake()
    }),
    ("address.state", "state name", || {
        address::en::StateName().fake()
    }),
    ("address.stateAbbr", "state abbreviation", || {
        address::en::StateAbbr().fake()
    }),
    ("address.timeZone", "time zone", || {
        address::en::TimeZone().fake()
    }),
    ("address.latitude", "latitude", || {
        address::en::Latitude().fake()
    }),
    ("address.longitude", "longitude", || {
        address::en::Longitude().fake()
    }),
    // ---- lorem ----
    ("lorem.word", "lorem word", || lorem::en::Word().fake()),
    ("lorem.sentence", "lorem sentence", || {
        lorem::en::Sentence(4..10).fake()
    }),
    ("lorem.paragraph", "lorem paragraph", || {
        lorem::en::Paragraph(3..6).fake()
    }),
    // ---- company ----
    ("company.name", "company name", || {
        company::en::CompanyName().fake()
    }),
    (
        "company.suffix",
        "company suffix (LLC, Group)",
        || company::en::CompanySuffix().fake(),
    ),
    (
        "company.catchPhrase",
        "company catch phrase",
        || company::en::CatchPhrase().fake(),
    ),
    ("company.bs", "company buzzword phrase", || {
        company::en::Bs().fake()
    }),
    // ---- phone ----
    (
        "phoneNumber.phoneNumber",
        "phone number",
        || phone_number::en::PhoneNumber().fake(),
    ),
    (
        "phoneNumber.cellPhone",
        "cell phone number",
        || phone_number::en::CellNumber().fake(),
    ),
    // ---- bool / color / number ----
    ("bool.bool", "random true/false", || {
        boolean::en::Boolean(50).fake::<bool>().to_string()
    }),
    ("color.name", "color name", || color_name()),
    ("color.hex", "hex color (#a1b2c3)", || {
        color::en::HexColor().fake()
    }),
    ("color.rgb", "rgb() color", || color::en::RgbColor().fake()),
    ("number.randomDigit", "random digit 0-9", || {
        number::en::Digit().fake()
    }),
    // ---- job ----
    ("job.title", "job title", || job::en::Title().fake()),
    ("job.seniority", "job seniority", || {
        job::en::Seniority().fake()
    }),
    ("job.field", "job field", || job::en::Field().fake()),
    ("job.position", "job position", || job::en::Position().fake()),
    // ---- core (documented outside the faker class list) ----
    ("email", "random email address", || {
        internet::en::FreeEmail().fake()
    }),
];

/// A plausible English color name. `fake` has no color-name table, so
/// this small hand list fills the gap for `$random.color.name`.
fn color_name() -> String {
    const COLORS: &[&str] = &[
        "red",
        "orange",
        "yellow",
        "green",
        "teal",
        "blue",
        "purple",
        "pink",
        "brown",
        "black",
        "white",
        "gray",
        "crimson",
        "azure",
        "ivory",
        "khaki",
        "lavender",
        "maroon",
        "navy",
        "olive",
        "silver",
        "violet",
    ];
    COLORS[rand::random_range(0..COLORS.len())].to_string()
}

/// Resolve `$random.name.lastName` (or the same with a trailing `()`)
/// against [`FAKER_METHODS`]; `None` when the path is unknown.
pub fn resolve(name: &str) -> Option<String> {
    let bare = name.strip_suffix("()").unwrap_or(name);
    let path = bare.strip_prefix("$random.")?;
    FAKER_METHODS
        .iter()
        .find(|(candidate, _, _)| *candidate == path)
        .map(|(_, _, generate)| generate())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn resolves_the_reported_case() {
        let value = resolve("$random.name.lastName").expect("lastName exists");
        assert!(!value.is_empty(), "lastName must be non-empty");
        assert!(!value.contains('$'), "generated value, not a placeholder");
    }

    #[test]
    fn resolves_bool_to_true_or_false() {
        for _ in 0..20 {
            let value = resolve("$random.bool.bool").expect("bool exists");
            assert!(value == "true" || value == "false", "got {value}");
        }
    }

    #[test]
    fn resolves_email_shape() {
        let value = resolve("$random.email").expect("email exists");
        assert!(value.contains('@') && !value.contains(' '), "got {value}");
    }

    #[test]
    fn accepts_empty_call_parens() {
        let plain = resolve("$random.name.firstName").expect("exists");
        let called = resolve("$random.name.firstName()").expect("exists with ()");
        // Both generate; just assert the () form resolves to a name-like value.
        assert!(!plain.is_empty() && !called.is_empty());
    }

    #[test]
    fn unknown_paths_return_none() {
        assert!(resolve("$random.beer.name").is_none());
        assert!(resolve("$random.totallyMadeUp").is_none());
    }

    #[test]
    fn every_method_generates_a_value() {
        for (path, _, generate) in FAKER_METHODS {
            let value = generate();
            assert!(
                !value.trim().is_empty(),
                "$random.{path} generated empty output"
            );
        }
    }

    #[test]
    fn paths_are_unique() {
        let seen: HashSet<&str> = FAKER_METHODS.iter().map(|(p, _, _)| *p).collect();
        assert_eq!(seen.len(), FAKER_METHODS.len(), "duplicate faker path");
    }
}
