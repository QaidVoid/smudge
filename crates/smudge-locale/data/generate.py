"""Writes src/languages.rs from the JSON packages of the Unicode CLDR.

Unpack the npm packages cldr-core, cldr-dates-full and cldr-numbers-full of one
version into folders of the same names, then run

    python3 -I data/generate.py FOLDER > src/languages.rs
    rustfmt src/languages.rs
"""

import json
import re
import sys
import unicodedata
from pathlib import Path

ROOT = Path(sys.argv[1])
LANGUAGES = """
af am ar ar-EG ar-SA az be bg bn bs ca cs cy da de de-AT de-CH el en en-001 en-AU en-CA en-GB
en-IN es es-419 es-MX et eu fa fi fil fr fr-CA fr-CH ga gl gu he hi hr hu hy id is it it-CH ja ka
kk km kn ko ky lo lt lv mk ml mn mr ms my nb ne nl nl-BE nn pa pl pt pt-PT ro ru sk sl sq sr
sr-Latn sv sw ta te th tr uk ur uz vi zh zh-Hant zh-Hant-HK zu
""".split()
DATES = 23
CATEGORIES = ["zero", "one", "two", "few", "many", "other"]
UNITS = ["second", "minute", "hour", "day", "week", "month", "year"]
DAYS = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"]


def read(package, path):
    return json.loads((ROOT / package / "package" / path).read_text())


def supplemental(name):
    return read("cldr-core", f"supplemental/{name}.json")["supplemental"]


def pattern(value):
    return value if isinstance(value, str) else value["_value"]


def joined(parts):
    parts = list(parts)
    assert not any("|" in part or "\n" in part for part in parts), parts
    return "|".join(parts)


def unlike(other, one):
    """The names in `other`, or nothing where they are the ones in `one`."""
    return "" if other == one else other


def main(name, tag, file):
    return read(f"cldr-{name}-full", f"main/{tag}/{file}.json")["main"][tag]


ROOT_CURRENCIES = {
    code: names["symbol"]
    for code, names in main("numbers", "und", "currencies")["numbers"]["currencies"].items()
    if names.get("symbol", code) != code and code != "XXX"
}


def currencies(tag):
    found = main("numbers", tag, "currencies")["numbers"]["currencies"]
    return joined(
        f"{code}{names['symbol']}"
        for code, names in found.items()
        if code != "XXX" and "symbol" in names and names["symbol"] != ROOT_CURRENCIES.get(code, code)
    )


def plural_rules(tag):
    rules = supplemental("plurals")["plurals-type-cardinal"]
    found = rules.get(tag) or rules[tag.split("-")[0]]
    return joined(
        f"{name}:{rule.split('@')[0].strip()}"
        for name in CATEGORIES[:-1]
        if (rule := found.get(f"pluralRule-count-{name}"))
    )


def relative(fields, unit, when, categories):
    patterns = fields[unit][f"relativeTime-type-{when}"]
    other = patterns["relativeTimePattern-count-other"]
    forms = [patterns.get(f"relativeTimePattern-count-{name}", other) for name in categories]
    return joined(forms if any(form != other for form in forms) else [other])


def language(tag):
    source = "no" if tag == "nb" else tag
    gregorian = main("dates", source, "ca-gregorian")["dates"]["calendars"]["gregorian"]
    fields = main("dates", source, "dateFields")["dates"]["fields"]
    numbers = main("numbers", source, "numbers")["numbers"]
    system = numbers["defaultNumberingSystem"]
    digits = supplemental("numberingSystems")["numberingSystems"][system]["_digits"]
    symbols = numbers[f"symbols-numberSystem-{system}"]
    likely = supplemental("likelySubtags")["likelySubtags"]
    subtags = tag.split("-")
    full = likely.get(tag) or likely[subtags[0]]
    script = next((part for part in subtags[1:] if len(part) == 4), full.split("-")[1])
    region = next((part for part in subtags[1:] if len(part) < 4), full.split("-")[2])

    standard = numbers[f"decimalFormats-numberSystem-{system}"]["standard"]
    group = "2" if standard.startswith("#,##,") else "3"
    currency = numbers[f"currencyFormats-numberSystem-{system}"]
    money_group = "2" if "#,##,##" in currency["standard"] else "3"
    percent = numbers[f"percentFormats-numberSystem-{system}"]["standard"]
    share_group = "2" if "#,##,##" in percent else "3"

    def amount(text):
        return re.sub(r"[#0][#,.0]*", "0", text)

    def names(kind, context, width):
        found = gregorian[kind][context][width]
        keys = DAYS if kind == "days" else map(str, range(1, 13))
        return joined(found[key] for key in keys)

    periods = gregorian["dayPeriods"]["format"]["abbreviated"]
    era = gregorian["eras"]["eraAbbr"]["1"]
    formats = gregorian["dateTimeFormats"]
    available = formats["availableFormats"]
    at = gregorian["dateTimeFormats-atTime"]["standard"]
    short_time = pattern(gregorian["timeFormats"]["short"])
    twelve = re.search("[hK]", short_time) is not None
    times = [short_time if twelve else available["hm"], available["Hm"] if twelve else short_time]
    rules = plural_rules(source)
    categories = [rule.split(":")[0] for rule in rules.split("|") if rule] + ["other"]
    months = names("months", "format", "wide")
    short_months = names("months", "format", "abbreviated")
    days = names("days", "format", "wide")
    short_days = names("days", "format", "abbreviated")
    ahead = "relative-type-1"
    back = "relative-type--1"
    values = [
        tag,
        script,
        region,
        digits[0],
        symbols["decimal"],
        symbols["group"],
        joined([symbols.get("currencyDecimal", symbols["decimal"]), symbols.get("currencyGroup", symbols["group"])]),
        symbols["minusSign"],
        symbols["nan"],
        group + money_group + share_group + numbers["minimumGroupingDigits"],
        amount(percent).replace("%", symbols["percentSign"]),
        amount(currency["standard"]),
        currencies(source),
        rules,
        months,
        unlike(names("months", "stand-alone", "wide"), months),
        short_months,
        unlike(names("months", "stand-alone", "abbreviated"), short_months),
        days,
        unlike(names("days", "stand-alone", "wide"), days),
        short_days,
        names("days", "stand-alone", "short"),
        joined([periods["am"], periods["pm"]]),
        *(pattern(gregorian["dateFormats"][width]).replace("G", f"'{era}'") for width in ["full", "long", "medium", "short"]),
        available["yMMMM"],
        "h" if twelve else "H",
        *(time.replace("B", "a") for time in times),
        joined(at[style] for style in ["full", "long", "medium", "short"]),
        joined(fields["day"][f"relative-type-{day}"] for day in ["-1", "0", "1"]),
        fields["second"]["relative-type-0"],
        joined([fields["month"][back], fields["month"][ahead]]),
        joined([fields["year"][back], fields["year"][ahead]]),
        *(relative(fields, unit, when, categories) for unit in UNITS for when in ["past", "future"]),
    ]
    assert not any("\n" in value for value in values), tag
    known = set("yMLEcdHhKma")
    for text in values[DATES:DATES + 5] + times:
        assert set(re.findall("[A-Za-z]", re.sub("'[^']*'", "", text.replace("B", "a")))) <= known, (tag, text)
    return values


def escaped(text):
    def one(character):
        if character in '"\\':
            return "\\" + character
        if character != " " and unicodedata.category(character) in ("Cf", "Zs", "Cc", "Mn", "Mc"):
            if unicodedata.category(character) in ("Cf", "Zs", "Cc"):
                return f"\\u{{{ord(character):x}}}"
        return character

    return "".join(map(one, text))


def written():
    version = read("cldr-core", "package.json")["version"]
    print("//! The languages whose formats an app can take, each with its own data.")
    print("//!")
    print("//! An app carries only the ones that it names.")
    print("//!")
    print(f"//! Written by `data/generate.py` from the Unicode CLDR {version}, whose license")
    print("//! is in `data/LICENSE-UNICODE`.")
    print()
    print("use crate::language::Language;")
    for tag in LANGUAGES:
        print()
        print(f"/// {english_name(tag)}, `{tag}`.")
        body = "\\n\\\n".join(re.sub("^ ", "\\\\u{20}", escaped(value)) for value in language(tag))
        print(f'pub static {tag.replace("-", "_").upper()}: Language = Language("\\\n{body}");')
    print()
    print("/// Every language, for the tests.")
    print("#[cfg(test)]")
    names = ", ".join("&" + tag.replace("-", "_").upper() for tag in LANGUAGES)
    print(f"pub(crate) static ALL: &[&Language] = &[{names}];")
    print()
    print("/// The days that weeks start with, where it is not Monday, and the regions.")
    print("pub(crate) const FIRST_DAYS: [(u8, &str); 3] = [")
    first = supplemental("weekData")["weekData"]["firstDay"]
    for day in ["fri", "sat", "sun"]:
        regions = " ".join(
            region for region, found in first.items() if found == day and "-" not in region
        )
        print(f'({DAYS.index(day)}, "{regions}"),')
    print("];")
    print()
    print("/// The symbols of currencies where a language has none of its own.")
    print("pub(crate) const CURRENCIES: &str = \"\\")
    print(escaped(joined(code + symbol for code, symbol in ROOT_CURRENCIES.items())) + '";')
    print()
    print("/// The digits after the point of the currencies that have not two.")
    print("pub(crate) const CURRENCY_DIGITS: [(usize, &str); 3] = [")
    fractions = supplemental("currencyData")["currencyData"]["fractions"]
    for count in ["0", "3", "4"]:
        codes = " ".join(
            code for code, found in fractions.items() if found["_digits"] == count
        )
        print(f'({count}, "{codes}"),')
    print("];")


def english_name(tag):
    names = read("cldr-localenames-full", "main/en/languages.json")
    names = names["main"]["en"]["localeDisplayNames"]["languages"]
    if tag in names:
        return names[tag]
    base, _, rest = tag.partition("-")
    if rest == "Hant-HK":
        return "Traditional Chinese for Hong Kong"
    if rest == "001":
        return f"{names[base]} outside of America"
    if rest == "Latn":
        return f"{names[base]} in Latin script"
    regions = read("cldr-localenames-full", "main/en/territories.json")
    regions = regions["main"]["en"]["localeDisplayNames"]["territories"]
    return f"{names[base]} for {regions[rest]}"


written()
