//! The languages whose formats an app can take, each with its own data.
//!
//! An app carries only the ones that it names.
//!
//! Written by `data/generate.py` from the Unicode CLDR 48.2.0, whose license
//! is in `data/LICENSE-UNICODE`.

use crate::language::Language;

/// Afrikaans, `af`.
pub static AF: Language = Language(
    "\
af\n\
Latn\n\
ZA\n\
0\n\
,\n\
\u{a0}\n\
,|\u{a0}\n\
-\n\
NaN\n\
3331\n\
0%\n\
¤0\n\
CADCAD|MXNMXN|PHPPHP|THB฿|USDUSD|ZARR\n\
one:n = 1\n\
Januarie|Februarie|Maart|April|Mei|Junie|Julie|Augustus|September|Oktober|November|Desember\n\
\n\
Jan.|Feb.|Mrt.|Apr.|Mei|Jun.|Jul.|Aug.|Sep.|Okt.|Nov.|Des.\n\
\n\
Maandag|Dinsdag|Woensdag|Donderdag|Vrydag|Saterdag|Sondag\n\
\n\
Ma.|Di.|Wo.|Do.|Vr.|Sa.|So.\n\
Ma.|Di.|Wo.|Do.|Vr.|Sa.|So.\n\
vm.|nm.\n\
EEEE dd MMMM y\n\
dd MMMM y\n\
dd MMM y\n\
y-MM-dd\n\
MMMM y\n\
H\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1} 'om' {0}|{1} 'om' {0}|{1} {0}|{1} {0}\n\
gister|vandag|môre\n\
nou\n\
verlede maand|volgende maand\n\
verlede jaar|volgende jaar\n\
{0} sekonde gelede|{0} sekondes gelede\n\
oor {0} sekonde|oor {0} sekondes\n\
{0} minuut gelede|{0} minute gelede\n\
oor {0} minuut|oor {0} minute\n\
{0} uur gelede\n\
oor {0} uur\n\
{0} dag gelede|{0} dae gelede\n\
oor {0} dag|oor {0} dae\n\
{0} week gelede|{0} weke gelede\n\
oor {0} week|oor {0} weke\n\
{0} maand gelede|{0} maande gelede\n\
oor {0} maand|oor {0} maande\n\
{0} jaar gelede\n\
oor {0} jaar",
);

/// Amharic, `am`.
pub static AM: Language = Language(
    "\
am\n\
Ethi\n\
ET\n\
0\n\
.\n\
,\n\
.|,\n\
-\n\
በቁጥር\u{a0}ሊገለጽ\u{a0}የማይችል\n\
3331\n\
0%\n\
¤0\n\
AUDAU$|ETBብር|PHPPHP|THB฿\n\
one:i = 0 or n = 1\n\
ጃንዋሪ|ፌብሩዋሪ|ማርች|ኤፕሪል|ሜይ|ጁን|ጁላይ|ኦገስት|ሴፕቴምበር|ኦክቶበር|ኖቬምበር|ዲሴምበር\n\
\n\
ጃን|ፌብ|ማርች|ኤፕሪ|ሜይ|ጁን|ጁላይ|ኦገስ|ሴፕቴ|ኦክቶ|ኖቬም|ዲሴም\n\
\n\
ሰኞ|ማክሰኞ|ረቡዕ|ሐሙስ|ዓርብ|ቅዳሜ|እሑድ\n\
\n\
ሰኞ|ማክሰ|ረቡዕ|ሐሙስ|ዓርብ|ቅዳሜ|እሑድ\n\
ሰ|ማ|ረ|ሐ|ዓ|ቅ|እ\n\
ጥዋት|ከሰዓት\n\
EEEE d MMMM y\n\
d MMMM y\n\
d MMM y\n\
dd/MM/y\n\
MMMM y\n\
h\n\
h:mm a\n\
HH:mm\n\
{1} {0}|{1} {0}|{1} {0}|{1} {0}\n\
ትናንት|ዛሬ|ነገ\n\
አሁን\n\
ያለፈው ወር|የሚቀጥለው ወር\n\
ያለፈው ዓመት|የሚቀጥለው ዓመት\n\
ከ{0} ሰከንድ በፊት|ከ{0} ሰከንዶች በፊት\n\
በ{0} ሰከንድ ውስጥ|በ{0} ሰከንዶች ውስጥ\n\
ከ{0} ደቂቃ በፊት|ከ{0} ደቂቃዎች በፊት\n\
በ{0} ደቂቃ ውስጥ|በ{0} ደቂቃዎች ውስጥ\n\
ከ{0} ሰዓት በፊት|ከ{0} ሰዓቶች በፊት\n\
በ{0} ሰዓት ውስጥ|በ{0} ሰዓቶች ውስጥ\n\
ከ{0} ቀን በፊት|ከ{0} ቀናት በፊት\n\
በ{0} ቀን ውስጥ|በ{0} ቀናት ውስጥ\n\
ከ{0} ሳምንት በፊት|ከ{0} ሳምንታት በፊት\n\
በ{0} ሳምንት ውስጥ|በ{0} ሳምንታት ውስጥ\n\
ከ{0} ወር በፊት|ከ{0} ወራት በፊት\n\
በ{0} ወር ውስጥ|በ{0} ወራት ውስጥ\n\
ከ{0} ዓመት በፊት|ከ{0} ዓመታት በፊት\n\
በ{0} ዓመታት ውስጥ",
);

/// Arabic, `ar`.
pub static AR: Language = Language(
    "\
ar\n\
Arab\n\
EG\n\
0\n\
.\n\
,\n\
.|,\n\
\u{200e}-\n\
ليس\u{a0}رقمًا\n\
3331\n\
0\u{200e}%\u{200e}\n\
\u{200f}0\u{a0}¤;\u{200f}-0\u{a0}¤\n\
AEDد.إ.\u{200f}|AUDAU$|BHDد.ب.\u{200f}|DZDد.ج.\u{200f}|EGPج.م.\u{200f}|GBPUK£|IQDد.ع.\u{200f}|IRRر.إ.|JODد.أ.\u{200f}|KWDد.ك.\u{200f}|LBPل.ل.\u{200f}|LYDد.ل.\u{200f}|MADد.م.\u{200f}|MRUأ.م.|OMRر.ع.\u{200f}|PHPPHP|QARر.ق.\u{200f}|SARر.س.\u{200f}|SDDد.س.\u{200f}|SDGج.س.|SYPل.س.\u{200f}|THB฿|TNDد.ت.\u{200f}|YERر.ي.\u{200f}\n\
zero:n = 0|one:n = 1|two:n = 2|few:n % 100 = 3..10|many:n % 100 = 11..99\n\
يناير|فبراير|مارس|أبريل|مايو|يونيو|يوليو|أغسطس|سبتمبر|أكتوبر|نوفمبر|ديسمبر\n\
\n\
يناير|فبراير|مارس|أبريل|مايو|يونيو|يوليو|أغسطس|سبتمبر|أكتوبر|نوفمبر|ديسمبر\n\
\n\
الاثنين|الثلاثاء|الأربعاء|الخميس|الجمعة|السبت|الأحد\n\
\n\
الاثنين|الثلاثاء|الأربعاء|الخميس|الجمعة|السبت|الأحد\n\
إثنين|ثلاثاء|أربعاء|خميس|جمعة|سبت|أحد\n\
ص|م\n\
EEEE، d MMMM y\n\
d MMMM y\n\
dd\u{200f}/MM\u{200f}/y\n\
d\u{200f}/M\u{200f}/y\n\
MMMM y\n\
h\n\
h:mm a\n\
HH:mm\n\
{1} في {0}|{1} في {0}|{1}، {0}|{1}، {0}\n\
أمس|اليوم|غدًا\n\
الآن\n\
الشهر الماضي|الشهر القادم\n\
السنة الماضية|السنة القادمة\n\
قبل {0} ثانية|قبل ثانية واحدة|قبل ثانيتين|قبل {0} ثوانِ|قبل {0} ثانية|قبل {0} ثانية\n\
خلال {0} ثانية|خلال ثانية واحدة|خلال ثانيتين|خلال {0} ثوانٍ|خلال {0} ثانية|خلال {0} ثانية\n\
قبل {0} دقيقة|قبل دقيقة واحدة|قبل دقيقتين|قبل {0} دقائق|قبل {0} دقيقة|قبل {0} دقيقة\n\
خلال {0} دقيقة|خلال دقيقة واحدة|خلال دقيقتين|خلال {0} دقائق|خلال {0} دقيقة|خلال {0} دقيقة\n\
قبل {0} ساعة|قبل ساعة واحدة|قبل ساعتين|قبل {0} ساعات|قبل {0} ساعة|قبل {0} ساعة\n\
خلال {0} ساعة|خلال ساعة واحدة|خلال ساعتين|خلال {0} ساعات|خلال {0} ساعة|خلال {0} ساعة\n\
قبل {0} يوم|قبل يوم واحد|قبل يومين|قبل {0} أيام|قبل {0} يومًا|قبل {0} يوم\n\
خلال {0} يوم|خلال يوم واحد|خلال يومين|خلال {0} أيام|خلال {0} يومًا|خلال {0} يوم\n\
قبل {0} أسبوع|قبل أسبوع واحد|قبل أسبوعين|قبل {0} أسابيع|قبل {0} أسبوعًا|قبل {0} أسبوع\n\
خلال {0} أسبوع|خلال أسبوع واحد|خلال أسبوعين|خلال {0} أسابيع|خلال {0} أسبوعًا|خلال {0} أسبوع\n\
قبل {0} شهر|قبل شهر واحد|قبل شهرين|قبل {0} أشهر|قبل {0} شهرًا|قبل {0} شهر\n\
خلال {0} شهر|خلال شهر واحد|خلال شهرين|خلال {0} أشهر|خلال {0} شهرًا|خلال {0} شهر\n\
قبل {0} سنة|قبل سنة واحدة|قبل سنتين|قبل {0} سنوات|قبل {0} سنة|قبل {0} سنة\n\
خلال {0} سنة|خلال سنة واحدة|خلال سنتين|خلال {0} سنوات|خلال {0} سنة|خلال {0} سنة",
);

/// Arabic for Egypt, `ar-EG`.
pub static AR_EG: Language = Language(
    "\
ar-EG\n\
Arab\n\
EG\n\
٠\n\
٫\n\
٬\n\
٫|٬\n\
\u{61c}-\n\
ليس\u{a0}رقمًا\n\
3331\n\
0٪\u{61c}\n\
\u{200f}0\u{a0}¤\n\
AEDد.إ.\u{200f}|AUDAU$|BHDد.ب.\u{200f}|DZDد.ج.\u{200f}|EGPج.م.\u{200f}|GBPUK£|IQDد.ع.\u{200f}|IRRر.إ.|JODد.أ.\u{200f}|KWDد.ك.\u{200f}|LBPل.ل.\u{200f}|LYDد.ل.\u{200f}|MADد.م.\u{200f}|MRUأ.م.|OMRر.ع.\u{200f}|PHPPHP|QARر.ق.\u{200f}|SARر.س.\u{200f}|SDDد.س.\u{200f}|SDGج.س.|SYPل.س.\u{200f}|THB฿|TNDد.ت.\u{200f}|YERر.ي.\u{200f}\n\
zero:n = 0|one:n = 1|two:n = 2|few:n % 100 = 3..10|many:n % 100 = 11..99\n\
يناير|فبراير|مارس|أبريل|مايو|يونيو|يوليو|أغسطس|سبتمبر|أكتوبر|نوفمبر|ديسمبر\n\
\n\
يناير|فبراير|مارس|أبريل|مايو|يونيو|يوليو|أغسطس|سبتمبر|أكتوبر|نوفمبر|ديسمبر\n\
\n\
الاثنين|الثلاثاء|الأربعاء|الخميس|الجمعة|السبت|الأحد\n\
\n\
الاثنين|الثلاثاء|الأربعاء|الخميس|الجمعة|السبت|الأحد\n\
إثنين|ثلاثاء|أربعاء|خميس|جمعة|سبت|أحد\n\
ص|م\n\
EEEE، d MMMM y\n\
d MMMM y\n\
dd\u{200f}/MM\u{200f}/y\n\
d\u{200f}/M\u{200f}/y\n\
MMMM y\n\
h\n\
h:mm a\n\
HH:mm\n\
{1} في {0}|{1} في {0}|{1}، {0}|{1}، {0}\n\
أمس|اليوم|غدًا\n\
الآن\n\
الشهر الماضي|الشهر القادم\n\
السنة الماضية|السنة القادمة\n\
قبل {0} ثانية|قبل ثانية واحدة|قبل ثانيتين|قبل {0} ثوانِ|قبل {0} ثانية|قبل {0} ثانية\n\
خلال {0} ثانية|خلال ثانية واحدة|خلال ثانيتين|خلال {0} ثوانٍ|خلال {0} ثانية|خلال {0} ثانية\n\
قبل {0} دقيقة|قبل دقيقة واحدة|قبل دقيقتين|قبل {0} دقائق|قبل {0} دقيقة|قبل {0} دقيقة\n\
خلال {0} دقيقة|خلال دقيقة واحدة|خلال دقيقتين|خلال {0} دقائق|خلال {0} دقيقة|خلال {0} دقيقة\n\
قبل {0} ساعة|قبل ساعة واحدة|قبل ساعتين|قبل {0} ساعات|قبل {0} ساعة|قبل {0} ساعة\n\
خلال {0} ساعة|خلال ساعة واحدة|خلال ساعتين|خلال {0} ساعات|خلال {0} ساعة|خلال {0} ساعة\n\
قبل {0} يوم|قبل يوم واحد|قبل يومين|قبل {0} أيام|قبل {0} يومًا|قبل {0} يوم\n\
خلال {0} يوم|خلال يوم واحد|خلال يومين|خلال {0} أيام|خلال {0} يومًا|خلال {0} يوم\n\
قبل {0} أسبوع|قبل أسبوع واحد|قبل أسبوعين|قبل {0} أسابيع|قبل {0} أسبوعًا|قبل {0} أسبوع\n\
خلال {0} أسبوع|خلال أسبوع واحد|خلال أسبوعين|خلال {0} أسابيع|خلال {0} أسبوعًا|خلال {0} أسبوع\n\
قبل {0} شهر|قبل شهر واحد|قبل شهرين|قبل {0} أشهر|قبل {0} شهرًا|قبل {0} شهر\n\
خلال {0} شهر|خلال شهر واحد|خلال شهرين|خلال {0} أشهر|خلال {0} شهرًا|خلال {0} شهر\n\
قبل {0} سنة|قبل سنة واحدة|قبل سنتين|قبل {0} سنوات|قبل {0} سنة|قبل {0} سنة\n\
خلال {0} سنة|خلال سنة واحدة|خلال سنتين|خلال {0} سنوات|خلال {0} سنة|خلال {0} سنة",
);

/// Arabic for Saudi Arabia, `ar-SA`.
pub static AR_SA: Language = Language(
    "\
ar-SA\n\
Arab\n\
SA\n\
٠\n\
٫\n\
٬\n\
٫|٬\n\
\u{61c}-\n\
ليس\u{a0}رقمًا\n\
3331\n\
0٪\u{61c}\n\
\u{200f}0\u{a0}¤\n\
AEDد.إ.\u{200f}|AUDAU$|BHDد.ب.\u{200f}|DZDد.ج.\u{200f}|EGPج.م.\u{200f}|GBPUK£|IQDد.ع.\u{200f}|IRRر.إ.|JODد.أ.\u{200f}|KWDد.ك.\u{200f}|LBPل.ل.\u{200f}|LYDد.ل.\u{200f}|MADد.م.\u{200f}|MRUأ.م.|OMRر.ع.\u{200f}|PHPPHP|QARر.ق.\u{200f}|SARر.س.\u{200f}|SDDد.س.\u{200f}|SDGج.س.|SYPل.س.\u{200f}|THB฿|TNDد.ت.\u{200f}|YERر.ي.\u{200f}\n\
zero:n = 0|one:n = 1|two:n = 2|few:n % 100 = 3..10|many:n % 100 = 11..99\n\
يناير|فبراير|مارس|أبريل|مايو|يونيو|يوليو|أغسطس|سبتمبر|أكتوبر|نوفمبر|ديسمبر\n\
\n\
يناير|فبراير|مارس|أبريل|مايو|يونيو|يوليو|أغسطس|سبتمبر|أكتوبر|نوفمبر|ديسمبر\n\
\n\
الاثنين|الثلاثاء|الأربعاء|الخميس|الجمعة|السبت|الأحد\n\
\n\
الاثنين|الثلاثاء|الأربعاء|الخميس|الجمعة|السبت|الأحد\n\
إثنين|ثلاثاء|أربعاء|خميس|جمعة|سبت|أحد\n\
ص|م\n\
EEEE، d MMMM y\n\
d MMMM y\n\
dd\u{200f}/MM\u{200f}/y\n\
d\u{200f}/M\u{200f}/y\n\
MMMM y\n\
h\n\
h:mm a\n\
HH:mm\n\
{1} في {0}|{1} في {0}|{1}، {0}|{1}، {0}\n\
أمس|اليوم|غدًا\n\
الآن\n\
الشهر الماضي|الشهر القادم\n\
السنة الماضية|السنة القادمة\n\
قبل {0} ثانية|قبل ثانية واحدة|قبل ثانيتين|قبل {0} ثوانِ|قبل {0} ثانية|قبل {0} ثانية\n\
خلال {0} ثانية|خلال ثانية واحدة|خلال ثانيتين|خلال {0} ثوانٍ|خلال {0} ثانية|خلال {0} ثانية\n\
قبل {0} دقيقة|قبل دقيقة واحدة|قبل دقيقتين|قبل {0} دقائق|قبل {0} دقيقة|قبل {0} دقيقة\n\
خلال {0} دقيقة|خلال دقيقة واحدة|خلال دقيقتين|خلال {0} دقائق|خلال {0} دقيقة|خلال {0} دقيقة\n\
قبل {0} ساعة|قبل ساعة واحدة|قبل ساعتين|قبل {0} ساعات|قبل {0} ساعة|قبل {0} ساعة\n\
خلال {0} ساعة|خلال ساعة واحدة|خلال ساعتين|خلال {0} ساعات|خلال {0} ساعة|خلال {0} ساعة\n\
قبل {0} يوم|قبل يوم واحد|قبل يومين|قبل {0} أيام|قبل {0} يومًا|قبل {0} يوم\n\
خلال {0} يوم|خلال يوم واحد|خلال يومين|خلال {0} أيام|خلال {0} يومًا|خلال {0} يوم\n\
قبل {0} أسبوع|قبل أسبوع واحد|قبل أسبوعين|قبل {0} أسابيع|قبل {0} أسبوعًا|قبل {0} أسبوع\n\
خلال {0} أسبوع|خلال أسبوع واحد|خلال أسبوعين|خلال {0} أسابيع|خلال {0} أسبوعًا|خلال {0} أسبوع\n\
قبل {0} شهر|قبل شهر واحد|قبل شهرين|قبل {0} أشهر|قبل {0} شهرًا|قبل {0} شهر\n\
خلال {0} شهر|خلال شهر واحد|خلال شهرين|خلال {0} أشهر|خلال {0} شهرًا|خلال {0} شهر\n\
قبل {0} سنة|قبل سنة واحدة|قبل سنتين|قبل {0} سنوات|قبل {0} سنة|قبل {0} سنة\n\
خلال {0} سنة|خلال سنة واحدة|خلال سنتين|خلال {0} سنوات|خلال {0} سنة|خلال {0} سنة",
);

/// Azerbaijani, `az`.
pub static AZ: Language = Language(
    "\
az\n\
Latn\n\
AZ\n\
0\n\
,\n\
.\n\
,|.\n\
-\n\
NaN\n\
3331\n\
0%\n\
0\u{a0}¤\n\
AZN₼|PHPPHP|THB฿\n\
one:n = 1\n\
yanvar|fevral|mart|aprel|may|iyun|iyul|avqust|sentyabr|oktyabr|noyabr|dekabr\n\
\n\
yan|fev|mar|apr|may|iyn|iyl|avq|sen|okt|noy|dek\n\
\n\
bazar ertəsi|çərşənbə axşamı|çərşənbə|cümə axşamı|cümə|şənbə|bazar\n\
\n\
B.e.|Ç.a.|Ç.|C.a.|C.|Ş.|B.\n\
B.E.|Ç.A.|Ç.|C.A.|C.|Ş.|B.\n\
AM|PM\n\
d MMMM y, EEEE\n\
d MMMM y\n\
d MMM y\n\
dd.MM.yy\n\
MMMM y\n\
H\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1}/{0}|{1}/{0}|{1}, {0}|{1}, {0}\n\
dünən|bu gün|sabah\n\
indi\n\
keçən ay|gələn ay\n\
keçən il|gələn il\n\
{0} saniyə öncə\n\
{0} saniyə ərzində\n\
{0} dəqiqə öncə\n\
{0} dəqiqə ərzində\n\
{0} saat öncə\n\
{0} saat ərzində\n\
{0} gün öncə\n\
{0} gün ərzində\n\
{0} həftə öncə\n\
{0} həftə ərzində\n\
{0} ay öncə\n\
{0} ay ərzində\n\
{0} il öncə\n\
{0} il ərzində",
);

/// Belarusian, `be`.
pub static BE: Language = Language(
    "\
be\n\
Cyrl\n\
BY\n\
0\n\
,\n\
\u{a0}\n\
,|\u{a0}\n\
-\n\
NaN\n\
3332\n\
0\u{a0}%\n\
0\u{a0}¤\n\
BRLBRL|BYNBr|CADCAD|JPY¥|NZDNZD|PHPPHP|RUB₽|USD$\n\
one:n % 10 = 1 and n % 100 != 11|few:n % 10 = 2..4 and n % 100 != 12..14|many:n % 10 = 0 or n % 10 = 5..9 or n % 100 = 11..14\n\
студзеня|лютага|сакавіка|красавіка|мая|чэрвеня|ліпеня|жніўня|верасня|кастрычніка|лістапада|снежня\n\
студзень|люты|сакавік|красавік|май|чэрвень|ліпень|жнівень|верасень|кастрычнік|лістапад|снежань\n\
сту|лют|сак|кра|мая|чэр|ліп|жні|вер|кас|ліс|сне\n\
сту|лют|сак|кра|май|чэр|ліп|жні|вер|кас|ліс|сне\n\
панядзелак|аўторак|серада|чацвер|пятніца|субота|нядзеля\n\
\n\
пн|аў|ср|чц|пт|сб|нд\n\
пн|аў|ср|чц|пт|сб|нд\n\
AM|PM\n\
EEEE, d MMMM y\u{202f}'г'.\n\
d MMMM y\u{202f}'г'.\n\
d MMM y\u{202f}'г'.\n\
d.MM.yy\n\
LLLL y\n\
H\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1} 'у' {0}|{1} 'у' {0}|{1}, {0}|{1}, {0}\n\
учора|сёння|заўтра\n\
цяпер\n\
у мінулым месяцы|у наступным месяцы\n\
летась|у наступным годзе\n\
{0} секунду таму|{0} секунды таму|{0} секунд таму|{0} секунды таму\n\
праз {0} секунду|праз {0} секунды|праз {0} секунд|праз {0} секунды\n\
{0} хвіліну таму|{0} хвіліны таму|{0} хвілін таму|{0} хвіліны таму\n\
праз {0} хвіліну|праз {0} хвіліны|праз {0} хвілін|праз {0} хвіліны\n\
{0} гадзіну таму|{0} гадзіны таму|{0} гадзін таму|{0} гадзіны таму\n\
праз {0} гадзіну|праз {0} гадзіны|праз {0} гадзін|праз {0} гадзіны\n\
{0} дзень таму|{0} дні таму|{0} дзён таму|{0} дня таму\n\
праз {0} дзень|праз {0} дні|праз {0} дзён|праз {0} дня\n\
{0} тыдзень таму|{0} тыдні таму|{0} тыдняў таму|{0} тыдня таму\n\
праз {0} тыдзень|праз {0} тыдні|праз {0} тыдняў|праз {0} тыдня\n\
{0} месяц таму|{0} месяцы таму|{0} месяцаў таму|{0} месяца таму\n\
праз {0} месяц|праз {0} месяцы|праз {0} месяцаў|праз {0} месяца\n\
{0} год таму|{0} гады таму|{0} гадоў таму|{0} года таму\n\
праз {0} год|праз {0} гады|праз {0} гадоў|праз {0} года",
);

/// Bulgarian, `bg`.
pub static BG: Language = Language(
    "\
bg\n\
Cyrl\n\
BG\n\
0\n\
,\n\
\u{a0}\n\
,|\u{a0}\n\
-\n\
NaN\n\
3332\n\
0%\n\
0\u{a0}¤\n\
AUDAUD|BGNлв.|BRLBRL|CADCAD|CNYCNY|GBPGBP|HKDHKD|ILSILS|INRINR|JPYJPY|KRWKRW|MXNMXN|NZDNZD|PHPPHP|TWDTWD|USDщ.д.|VNDVND|XCDXCD\n\
one:n = 1\n\
януари|февруари|март|април|май|юни|юли|август|септември|октомври|ноември|декември\n\
\n\
яну|фев|март|апр|май|юни|юли|авг|сеп|окт|ное|дек\n\
\n\
понеделник|вторник|сряда|четвъртък|петък|събота|неделя\n\
\n\
пн|вт|ср|чт|пт|сб|нд\n\
пн|вт|ср|чт|пт|сб|нд\n\
am|pm\n\
EEEE, d MMMM y\u{202f}'г'.\n\
d MMMM y\u{202f}'г'.\n\
d.MM.y\u{202f}'г'.\n\
d.MM.yy\u{202f}'г'.\n\
MMMM y\u{202f}'г'.\n\
H\n\
h:mm 'ч'. a\n\
H:mm\n\
{1} 'в' {0}|{1} 'в' {0}|{1}, {0}|{1}, {0}\n\
вчера|днес|утре\n\
сега\n\
предходен месец|следващ месец\n\
миналата година|следващата година\n\
преди {0} секунда|преди {0} секунди\n\
след {0} секунда|след {0} секунди\n\
преди {0} минута|преди {0} минути\n\
след {0} минута|след {0} минути\n\
преди {0} час|преди {0} часа\n\
след {0} час|след {0} часа\n\
преди {0} ден|преди {0} дни\n\
след {0} ден|след {0} дни\n\
преди {0} седмица|преди {0} седмици\n\
след {0} седмица|след {0} седмици\n\
преди {0} месец|преди {0} месеца\n\
след {0} месец|след {0} месеца\n\
преди {0} година|преди {0} години\n\
след {0} година|след {0} години",
);

/// Bangla, `bn`.
pub static BN: Language = Language(
    "\
bn\n\
Beng\n\
BD\n\
০\n\
.\n\
,\n\
.|,\n\
-\n\
NaN\n\
2231\n\
0%\n\
0¤\n\
BDT৳|PHPPHP|THB฿\n\
one:i = 0 or n = 1\n\
জানুয়ারি|ফেব্রুয়ারি|মার্চ|এপ্রিল|মে|জুন|জুলাই|আগস্ট|সেপ্টেম্বর|অক্টোবর|নভেম্বর|ডিসেম্বর\n\
\n\
জানু|ফেব|মার্চ|এপ্রি|মে|জুন|জুল|আগ|সেপ|অক্টো|নভে|ডিসে\n\
জানু|ফেব|মার্চ|এপ্রিল|মে|জুন|জুলাই|আগস্ট|সেপ্ট|অক্টো|নভেম্বর|ডিসে\n\
সোমবার|মঙ্গলবার|বুধবার|বৃহস্পতিবার|শুক্রবার|শনিবার|রবিবার\n\
\n\
সোম|মঙ্গল|বুধ|বৃহস্পতি|শুক্র|শনি|রবি\n\
সোঃ|মঃ|বুঃ|বৃঃ|শুঃ|শনি|রঃ\n\
AM|PM\n\
EEEE, d MMMM, y\n\
d MMMM, y\n\
d MMM, y\n\
d/M/yy\n\
MMMM y\n\
h\n\
h:mm a\n\
HH:mm\n\
{1} এ {0}|{1} এ {0}|{1}, {0}|{1}, {0}\n\
গতকাল|আজ|আগামীকাল\n\
এখন\n\
গত মাস|পরের মাস\n\
গত বছর|পরের বছর\n\
{0} সেকেন্ড আগে|{0} সেকেন্ড পূর্বে\n\
{0} সেকেন্ডে\n\
{0} মিনিট আগে\n\
{0} মিনিটে\n\
{0} ঘণ্টা আগে\n\
{0} ঘণ্টায়\n\
{0} দিন আগে\n\
{0} দিনের মধ্যে\n\
{0} সপ্তাহ আগে\n\
{0} সপ্তাহে\n\
{0} মাস আগে\n\
{0} মাসে\n\
{0} বছর পূর্বে\n\
{0} বছরে",
);

/// Bosnian, `bs`.
pub static BS: Language = Language(
    "\
bs\n\
Latn\n\
BA\n\
0\n\
,\n\
.\n\
,|.\n\
-\n\
NaN\n\
3331\n\
0%\n\
0\u{a0}¤\n\
AUDAUD|BAMKM|BRLBRL|CADCAD|CNYCNY|GBPGBP|HKDHKD|HRKkn|ILSILS|JPY¥|MXNMXN|NZDNZD|PHPPHP|RSDdin.|THB฿|USDUSD|XCDXCD|XPFXPF\n\
one:v = 0 and i % 10 = 1 and i % 100 != 11 or f % 10 = 1 and f % 100 != 11|few:v = 0 and i % 10 = 2..4 and i % 100 != 12..14 or f % 10 = 2..4 and f % 100 != 12..14\n\
januar|februar|mart|april|maj|juni|juli|august|septembar|oktobar|novembar|decembar\n\
\n\
jan|feb|mar|apr|maj|jun|jul|aug|sep|okt|nov|dec\n\
\n\
ponedjeljak|utorak|srijeda|četvrtak|petak|subota|nedjelja\n\
\n\
pon|uto|sri|čet|pet|sub|ned\n\
pon|uto|sri|čet|pet|sub|ned\n\
a.\u{202f}m.|p.\u{202f}m.\n\
EEEE, d. MMMM y.\n\
d. MMMM y.\n\
d. MMM y.\n\
d. M. y.\n\
LLLL y.\n\
H\n\
hh:mm\u{202f}a\n\
HH:mm\n\
{1} 'u' {0}|{1} 'u' {0}|{1} 'u' {0}|{1} 'u' {0}\n\
jučer|danas|sutra\n\
sada\n\
prošli mjesec|sljedeći mjesec\n\
prošle godine|sljedeće godine\n\
prije {0} sekundu|prije {0} sekunde|prije {0} sekundi\n\
za {0} sekundu|za {0} sekunde|za {0} sekundi\n\
prije {0} minutu|prije {0} minute|prije {0} minuta\n\
za {0} minutu|za {0} minute|za {0} minuta\n\
prije {0} sat|prije {0} sata|prije {0} sati\n\
za {0} sat|za {0} sata|za {0} sati\n\
prije {0} dan|prije {0} dana|prije {0} dana\n\
za {0} dan|za {0} dana|za {0} dana\n\
prije {0} sedmicu|prije {0} sedmice|prije {0} sedmica\n\
za {0} sedmicu|za {0} sedmice|za {0} sedmica\n\
prije {0} mjesec|prije {0} mjeseca|prije {0} mjeseci\n\
za {0} mjesec|za {0} mjeseca|za {0} mjeseci\n\
prije {0} godinu|prije {0} godine|prije {0} godina\n\
za {0} godinu|za {0} godine|za {0} godina",
);

/// Catalan, `ca`.
pub static CA: Language = Language(
    "\
ca\n\
Latn\n\
ES\n\
0\n\
,\n\
.\n\
,|.\n\
-\n\
NaN\n\
3331\n\
0\u{a0}%\n\
0\u{a0}¤\n\
AUDAU$|BRLBRL|CADCAD|CNYCNY|ESP₧|JPY¥|MXNMXN|PHPPHP|THB฿|USDUSD|XCDXCD|XCGXCG\n\
one:i = 1 and v = 0|many:e = 0 and i != 0 and i % 1000000 = 0 and v = 0 or e != 0..5\n\
de gener|de febrer|de març|d’abril|de maig|de juny|de juliol|d’agost|de setembre|d’octubre|de novembre|de desembre\n\
gener|febrer|març|abril|maig|juny|juliol|agost|setembre|octubre|novembre|desembre\n\
de gen.|de febr.|de març|d’abr.|de maig|de juny|de jul.|d’ag.|de set.|d’oct.|de nov.|de des.\n\
gen.|febr.|març|abr.|maig|juny|jul.|ag.|set.|oct.|nov.|des.\n\
dilluns|dimarts|dimecres|dijous|divendres|dissabte|diumenge\n\
\n\
dl.|dt.|dc.|dj.|dv.|ds.|dg.\n\
dl.|dt.|dc.|dj.|dv.|ds.|dg.\n\
a.\u{202f}m.|p.\u{202f}m.\n\
EEEE, d MMMM 'del' y\n\
d MMMM 'del' y\n\
d MMM y\n\
d/M/yy\n\
LLLL 'del' y\n\
H\n\
h:mm\u{202f}a\n\
H:mm\n\
{1}, 'a' 'les' {0}|{1}, 'a' 'les' {0}|{1}, {0}|{1} {0}\n\
ahir|avui|demà\n\
ara\n\
el mes passat|el mes que ve\n\
l’any passat|l’any que ve\n\
fa {0} segon|fa {0} segons|fa {0} segons\n\
d’aquí a {0} segon|d’aquí a {0} segons|d’aquí a {0} segons\n\
fa {0} minut|fa {0} minuts|fa {0} minuts\n\
d’aquí a {0} minut|d’aquí a {0} minuts|d’aquí a {0} minuts\n\
fa {0} hora|fa {0} hores|fa {0} hores\n\
d’aquí a {0} hora|d’aquí a {0} hores|d’aquí a {0} hores\n\
fa {0} dia|fa {0} dies|fa {0} dies\n\
d’aquí a {0} dia|d’aquí a {0} dies|d’aquí a {0} dies\n\
fa {0} setmana|fa {0} setmanes|fa {0} setmanes\n\
d’aquí a {0} setmana|d’aquí a {0} setmanes|d’aquí a {0} setmanes\n\
fa {0} mes|fa {0} mesos|fa {0} mesos\n\
d’aquí a {0} mes|d’aquí a {0} mesos|d’aquí a {0} mesos\n\
fa {0} any|fa {0} anys|fa {0} anys\n\
d’aquí a {0} any|d’aquí a {0} anys|d’aquí a {0} anys",
);

/// Czech, `cs`.
pub static CS: Language = Language(
    "\
cs\n\
Latn\n\
CZ\n\
0\n\
,\n\
\u{a0}\n\
,|\u{a0}\n\
-\n\
NaN\n\
3331\n\
0\u{a0}%\n\
0\u{a0}¤\n\
AUDAU$|CSKKčs|CZKKč|ILSILS|INRINR|PHPPHP|VNDVND|XEUECU\n\
one:i = 1 and v = 0|few:i = 2..4 and v = 0|many:v != 0\n\
ledna|února|března|dubna|května|června|července|srpna|září|října|listopadu|prosince\n\
leden|únor|březen|duben|květen|červen|červenec|srpen|září|říjen|listopad|prosinec\n\
led|úno|bře|dub|kvě|čvn|čvc|srp|zář|říj|lis|pro\n\
\n\
pondělí|úterý|středa|čtvrtek|pátek|sobota|neděle\n\
\n\
po|út|st|čt|pá|so|ne\n\
po|út|st|čt|pá|so|ne\n\
dop.|odp.\n\
EEEE d. MMMM y\n\
d. MMMM y\n\
d. M. y\n\
dd.MM.yy\n\
LLLL y\n\
H\n\
h:mm\u{202f}a\n\
H:mm\n\
{1} 'v' {0}|{1} 'v' {0}|{1} {0}|{1} {0}\n\
včera|dnes|zítra\n\
nyní\n\
minulý měsíc|příští měsíc\n\
minulý rok|příští rok\n\
před {0} sekundou|před {0} sekundami|před {0} sekundy|před {0} sekundami\n\
za {0} sekundu|za {0} sekundy|za {0} sekundy|za {0} sekund\n\
před {0} minutou|před {0} minutami|před {0} minuty|před {0} minutami\n\
za {0} minutu|za {0} minuty|za {0} minuty|za {0} minut\n\
před {0} hodinou|před {0} hodinami|před {0} hodiny|před {0} hodinami\n\
za {0} hodinu|za {0} hodiny|za {0} hodiny|za {0} hodin\n\
před {0} dnem|před {0} dny|před {0} dne|před {0} dny\n\
za {0} den|za {0} dny|za {0} dne|za {0} dní\n\
před {0} týdnem|před {0} týdny|před {0} týdne|před {0} týdny\n\
za {0} týden|za {0} týdny|za {0} týdne|za {0} týdnů\n\
před {0} měsícem|před {0} měsíci|před {0} měsíce|před {0} měsíci\n\
za {0} měsíc|za {0} měsíce|za {0} měsíce|za {0} měsíců\n\
před {0} rokem|před {0} lety|před {0} roku|před {0} lety\n\
za {0} rok|za {0} roky|za {0} roku|za {0} let",
);

/// Welsh, `cy`.
pub static CY: Language = Language(
    "\
cy\n\
Latn\n\
GB\n\
0\n\
.\n\
,\n\
.|,\n\
-\n\
NaN\n\
3331\n\
0%\n\
¤0\n\
KRWKRW|PHPPHP|THB฿\n\
zero:n = 0|one:n = 1|two:n = 2|few:n = 3|many:n = 6\n\
Ionawr|Chwefror|Mawrth|Ebrill|Mai|Mehefin|Gorffennaf|Awst|Medi|Hydref|Tachwedd|Rhagfyr\n\
\n\
Ion|Chwef|Maw|Ebr|Mai|Meh|Gorff|Awst|Medi|Hyd|Tach|Rhag\n\
Ion|Chw|Maw|Ebr|Mai|Meh|Gor|Awst|Medi|Hyd|Tach|Rhag\n\
Dydd Llun|Dydd Mawrth|Dydd Mercher|Dydd Iau|Dydd Gwener|Dydd Sadwrn|Dydd Sul\n\
\n\
Llun|Maw|Mer|Iau|Gwen|Sad|Sul\n\
Ll|Ma|Me|Ia|Gw|Sa|Su\n\
AM|PM\n\
EEEE, d MMMM y\n\
d MMMM y\n\
d MMM y\n\
dd/MM/yy\n\
MMMM y\n\
H\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1} 'am' {0}|{1} 'am' {0}|{1}, {0}|{1}, {0}\n\
ddoe|heddiw|yfory\n\
nawr\n\
mis diwethaf|mis nesaf\n\
llynedd|blwyddyn nesaf\n\
{0} eiliad yn ôl\n\
ymhen {0} eiliad\n\
{0} munud yn ôl\n\
ymhen {0} munud\n\
{0} awr yn ôl\n\
ymhen {0} awr|ymhen awr|ymhen {0} awr|ymhen {0} awr|ymhen {0} awr|ymhen {0} awr\n\
{0} diwrnod yn ôl|{0} diwrnod yn ôl|{0} ddiwrnod yn ôl|{0} diwrnod yn ôl|{0} diwrnod yn ôl|{0} diwrnod yn ôl\n\
ymhen {0} diwrnod|ymhen diwrnod|ymhen deuddydd|ymhen {0} diwrnod|ymhen {0} diwrnod|ymhen {0} diwrnod\n\
{0} wythnos yn ôl\n\
ymhen {0} wythnos|ymhen wythnos|ymhen pythefnos|ymhen {0} wythnos|ymhen {0} wythnos|ymhen {0} wythnos\n\
{0} mis yn ôl|{0} mis yn ôl|{0} fis yn ôl|{0} mis yn ôl|{0} mis yn ôl|{0} mis yn ôl\n\
ymhen {0} mis|ymhen mis|ymhen deufis|ymhen {0} mis|ymhen {0} mis|ymhen {0} mis\n\
{0} o flynyddoedd yn ôl|blwyddyn yn ôl|{0} flynedd yn ôl|{0} o flynyddoedd yn ôl|{0} o flynyddoedd yn ôl|{0} o flynyddoedd yn ôl\n\
ymhen {0} o flynyddoedd|ymhen blwyddyn|ymhen {0} flynedd|ymhen {0} blynedd|ymhen {0} blynedd|ymhen {0} mlynedd",
);

/// Danish, `da`.
pub static DA: Language = Language(
    "\
da\n\
Latn\n\
DK\n\
0\n\
,\n\
.\n\
,|.\n\
-\n\
NaN\n\
3331\n\
0\u{a0}%\n\
0\u{a0}¤\n\
AUDAU$|DKKkr.|PHPPHP|THB฿\n\
one:n = 1 or t != 0 and i = 0,1\n\
januar|februar|marts|april|maj|juni|juli|august|september|oktober|november|december\n\
\n\
jan.|feb.|mar.|apr.|maj|jun.|jul.|aug.|sep.|okt.|nov.|dec.\n\
\n\
mandag|tirsdag|onsdag|torsdag|fredag|lørdag|søndag\n\
\n\
man.|tirs.|ons.|tors.|fre.|lør.|søn.\n\
ma.|ti.|on.|to.|fr.|lø.|sø.\n\
AM|PM\n\
EEEE 'den' d. MMMM y\n\
d. MMMM y\n\
d. MMM y\n\
dd.MM.y\n\
MMMM y\n\
H\n\
h.mm\u{202f}a\n\
HH.mm\n\
{1} 'kl'. {0}|{1} 'kl'. {0}|{1}, {0}|{1}, {0}\n\
i går|i dag|i morgen\n\
nu\n\
sidste måned|næste måned\n\
sidste år|næste år\n\
for {0} sekund siden|for {0} sekunder siden\n\
om {0} sekund|om {0} sekunder\n\
for {0} minut siden|for {0} minutter siden\n\
om {0} minut|om {0} minutter\n\
for {0} time siden|for {0} timer siden\n\
om {0} time|om {0} timer\n\
for {0} dag siden|for {0} dage siden\n\
om {0} dag|om {0} dage\n\
for {0} uge siden|for {0} uger siden\n\
om {0} uge|om {0} uger\n\
for {0} måned siden|for {0} måneder siden\n\
om {0} måned|om {0} måneder\n\
for {0} år siden\n\
om {0} år",
);

/// German, `de`.
pub static DE: Language = Language(
    "\
de\n\
Latn\n\
DE\n\
0\n\
,\n\
.\n\
,|.\n\
-\n\
NaN\n\
3331\n\
0\u{a0}%\n\
0\u{a0}¤\n\
ATSöS|AUDAU$|BGMBGK|BGOBGJ|DEMDM|JPY¥|PHPPHP|THB฿|USD$\n\
one:i = 1 and v = 0\n\
Januar|Februar|März|April|Mai|Juni|Juli|August|September|Oktober|November|Dezember\n\
\n\
Jan.|Feb.|März|Apr.|Mai|Juni|Juli|Aug.|Sept.|Okt.|Nov.|Dez.\n\
Jan|Feb|Mär|Apr|Mai|Jun|Jul|Aug|Sep|Okt|Nov|Dez\n\
Montag|Dienstag|Mittwoch|Donnerstag|Freitag|Samstag|Sonntag\n\
\n\
Mo.|Di.|Mi.|Do.|Fr.|Sa.|So.\n\
Mo.|Di.|Mi.|Do.|Fr.|Sa.|So.\n\
AM|PM\n\
EEEE, d. MMMM y\n\
d. MMMM y\n\
dd.MM.y\n\
dd.MM.yy\n\
MMMM y\n\
H\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1} 'um' {0}|{1} 'um' {0}|{1}, {0}|{1}, {0}\n\
gestern|heute|morgen\n\
jetzt\n\
letzten Monat|nächsten Monat\n\
letztes Jahr|nächstes Jahr\n\
vor {0} Sekunde|vor {0} Sekunden\n\
in {0} Sekunde|in {0} Sekunden\n\
vor {0} Minute|vor {0} Minuten\n\
in {0} Minute|in {0} Minuten\n\
vor {0} Stunde|vor {0} Stunden\n\
in {0} Stunde|in {0} Stunden\n\
vor {0} Tag|vor {0} Tagen\n\
in {0} Tag|in {0} Tagen\n\
vor {0} Woche|vor {0} Wochen\n\
in {0} Woche|in {0} Wochen\n\
vor {0} Monat|vor {0} Monaten\n\
in {0} Monat|in {0} Monaten\n\
vor {0} Jahr|vor {0} Jahren\n\
in {0} Jahr|in {0} Jahren",
);

/// Austrian German, `de-AT`.
pub static DE_AT: Language = Language(
    "\
de-AT\n\
Latn\n\
AT\n\
0\n\
,\n\
\u{a0}\n\
,|.\n\
-\n\
NaN\n\
3331\n\
0\u{a0}%\n\
¤\u{a0}0\n\
ATSöS|AUDAU$|BGMBGK|BGOBGJ|DEMDM|JPY¥|PHPPHP|THB฿|USD$\n\
one:i = 1 and v = 0\n\
Jänner|Februar|März|April|Mai|Juni|Juli|August|September|Oktober|November|Dezember\n\
\n\
Jän.|Feb.|März|Apr.|Mai|Juni|Juli|Aug.|Sep.|Okt.|Nov.|Dez.\n\
Jän|Feb|Mär|Apr|Mai|Jun|Jul|Aug|Sep|Okt|Nov|Dez\n\
Montag|Dienstag|Mittwoch|Donnerstag|Freitag|Samstag|Sonntag\n\
\n\
Mo.|Di.|Mi.|Do.|Fr.|Sa.|So.\n\
Mo.|Di.|Mi.|Do.|Fr.|Sa.|So.\n\
AM|PM\n\
EEEE, d. MMMM y\n\
d. MMMM y\n\
dd.MM.y\n\
dd.MM.yy\n\
MMMM y\n\
H\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1} 'um' {0}|{1} 'um' {0}|{1}, {0}|{1}, {0}\n\
gestern|heute|morgen\n\
jetzt\n\
letzten Monat|nächsten Monat\n\
letztes Jahr|nächstes Jahr\n\
vor {0} Sekunde|vor {0} Sekunden\n\
in {0} Sekunde|in {0} Sekunden\n\
vor {0} Minute|vor {0} Minuten\n\
in {0} Minute|in {0} Minuten\n\
vor {0} Stunde|vor {0} Stunden\n\
in {0} Stunde|in {0} Stunden\n\
vor {0} Tag|vor {0} Tagen\n\
in {0} Tag|in {0} Tagen\n\
vor {0} Woche|vor {0} Wochen\n\
in {0} Woche|in {0} Wochen\n\
vor {0} Monat|vor {0} Monaten\n\
in {0} Monat|in {0} Monaten\n\
vor {0} Jahr|vor {0} Jahren\n\
in {0} Jahr|in {0} Jahren",
);

/// Swiss High German, `de-CH`.
pub static DE_CH: Language = Language(
    "\
de-CH\n\
Latn\n\
CH\n\
0\n\
.\n\
'\n\
.|'\n\
-\n\
NaN\n\
3331\n\
0%\n\
¤\u{a0}0;¤-0\n\
ATSöS|AUDAU$|BGMBGK|BGOBGJ|DEMDM|EUREUR|JPY¥|PHPPHP|THB฿|USD$\n\
one:i = 1 and v = 0\n\
Januar|Februar|März|April|Mai|Juni|Juli|August|September|Oktober|November|Dezember\n\
\n\
Jan.|Feb.|März|Apr.|Mai|Juni|Juli|Aug.|Sept.|Okt.|Nov.|Dez.\n\
Jan|Feb|Mär|Apr|Mai|Jun|Jul|Aug|Sep|Okt|Nov|Dez\n\
Montag|Dienstag|Mittwoch|Donnerstag|Freitag|Samstag|Sonntag\n\
\n\
Mo.|Di.|Mi.|Do.|Fr.|Sa.|So.\n\
Mo|Di|Mi|Do|Fr|Sa|So\n\
AM|PM\n\
EEEE, d. MMMM y\n\
d. MMMM y\n\
dd.MM.y\n\
dd.MM.yy\n\
MMMM y\n\
H\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1} 'um' {0}|{1} 'um' {0}|{1}, {0}|{1}, {0}\n\
gestern|heute|morgen\n\
jetzt\n\
letzten Monat|nächsten Monat\n\
letztes Jahr|nächstes Jahr\n\
vor {0} Sekunde|vor {0} Sekunden\n\
in {0} Sekunde|in {0} Sekunden\n\
vor {0} Minute|vor {0} Minuten\n\
in {0} Minute|in {0} Minuten\n\
vor {0} Stunde|vor {0} Stunden\n\
in {0} Stunde|in {0} Stunden\n\
vor {0} Tag|vor {0} Tagen\n\
in {0} Tag|in {0} Tagen\n\
vor {0} Woche|vor {0} Wochen\n\
in {0} Woche|in {0} Wochen\n\
vor {0} Monat|vor {0} Monaten\n\
in {0} Monat|in {0} Monaten\n\
vor {0} Jahr|vor {0} Jahren\n\
in {0} Jahr|in {0} Jahren",
);

/// Greek, `el`.
pub static EL: Language = Language(
    "\
el\n\
Grek\n\
GR\n\
0\n\
,\n\
.\n\
,|.\n\
-\n\
NaN\n\
3331\n\
0%\n\
0\u{a0}¤\n\
GRDΔρχ|PHPPHP|THB฿|USD$\n\
one:n = 1\n\
Ιανουαρίου|Φεβρουαρίου|Μαρτίου|Απριλίου|Μαΐου|Ιουνίου|Ιουλίου|Αυγούστου|Σεπτεμβρίου|Οκτωβρίου|Νοεμβρίου|Δεκεμβρίου\n\
Ιανουάριος|Φεβρουάριος|Μάρτιος|Απρίλιος|Μάιος|Ιούνιος|Ιούλιος|Αύγουστος|Σεπτέμβριος|Οκτώβριος|Νοέμβριος|Δεκέμβριος\n\
Ιαν|Φεβ|Μαρ|Απρ|Μαΐ|Ιουν|Ιουλ|Αυγ|Σεπ|Οκτ|Νοε|Δεκ\n\
Ιαν|Φεβ|Μάρ|Απρ|Μάι|Ιούν|Ιούλ|Αύγ|Σεπ|Οκτ|Νοέ|Δεκ\n\
Δευτέρα|Τρίτη|Τετάρτη|Πέμπτη|Παρασκευή|Σάββατο|Κυριακή\n\
\n\
Δευ|Τρί|Τετ|Πέμ|Παρ|Σάβ|Κυρ\n\
Δε|Τρ|Τε|Πέ|Πα|Σά|Κυ\n\
π.μ.|μ.μ.\n\
EEEE d MMMM y\n\
d MMMM y\n\
d MMM y\n\
d/M/yy\n\
LLLL y\n\
h\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1} στις {0}|{1} στις {0}|{1}, {0}|{1}, {0}\n\
χθες|σήμερα|αύριο\n\
τώρα\n\
προηγούμενος μήνας|επόμενος μήνας\n\
πέρσι|επόμενο έτος\n\
πριν από {0} δευτερόλεπτο|πριν από {0} δευτερόλεπτα\n\
σε {0} δευτερόλεπτο|σε {0} δευτερόλεπτα\n\
πριν από {0} λεπτό|πριν από {0} λεπτά\n\
σε {0} λεπτό|σε {0} λεπτά\n\
πριν από {0} ώρα|πριν από {0} ώρες\n\
σε {0} ώρα|σε {0} ώρες\n\
πριν από {0} ημέρα|πριν από {0} ημέρες\n\
σε {0} ημέρα|σε {0} ημέρες\n\
πριν από {0} εβδομάδα|πριν από {0} εβδομάδες\n\
σε {0} εβδομάδα|σε {0} εβδομάδες\n\
πριν από {0} μήνα|πριν από {0} μήνες\n\
σε {0} μήνα|σε {0} μήνες\n\
πριν από {0} έτος|πριν από {0} έτη\n\
σε {0} έτος|σε {0} έτη",
);

/// English, `en`.
pub static EN: Language = Language(
    "\
en\n\
Latn\n\
US\n\
0\n\
.\n\
,\n\
.|,\n\
-\n\
NaN\n\
3331\n\
0%\n\
¤0\n\
JPY¥|USD$\n\
one:i = 1 and v = 0\n\
January|February|March|April|May|June|July|August|September|October|November|December\n\
\n\
Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec\n\
\n\
Monday|Tuesday|Wednesday|Thursday|Friday|Saturday|Sunday\n\
\n\
Mon|Tue|Wed|Thu|Fri|Sat|Sun\n\
Mo|Tu|We|Th|Fr|Sa|Su\n\
AM|PM\n\
EEEE, MMMM d, y\n\
MMMM d, y\n\
MMM d, y\n\
M/d/yy\n\
MMMM y\n\
h\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1} 'at' {0}|{1} 'at' {0}|{1}, {0}|{1}, {0}\n\
yesterday|today|tomorrow\n\
now\n\
last month|next month\n\
last year|next year\n\
{0} second ago|{0} seconds ago\n\
in {0} second|in {0} seconds\n\
{0} minute ago|{0} minutes ago\n\
in {0} minute|in {0} minutes\n\
{0} hour ago|{0} hours ago\n\
in {0} hour|in {0} hours\n\
{0} day ago|{0} days ago\n\
in {0} day|in {0} days\n\
{0} week ago|{0} weeks ago\n\
in {0} week|in {0} weeks\n\
{0} month ago|{0} months ago\n\
in {0} month|in {0} months\n\
{0} year ago|{0} years ago\n\
in {0} year|in {0} years",
);

/// English outside of America, `en-001`.
pub static EN_001: Language = Language(
    "\
en-001\n\
Latn\n\
001\n\
0\n\
.\n\
,\n\
.|,\n\
-\n\
NaN\n\
3331\n\
0%\n\
¤0\n\
\n\
one:i = 1 and v = 0\n\
January|February|March|April|May|June|July|August|September|October|November|December\n\
\n\
Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sept|Oct|Nov|Dec\n\
\n\
Monday|Tuesday|Wednesday|Thursday|Friday|Saturday|Sunday\n\
\n\
Mon|Tue|Wed|Thu|Fri|Sat|Sun\n\
Mo|Tu|We|Th|Fr|Sa|Su\n\
am|pm\n\
EEEE, d MMMM y\n\
d MMMM y\n\
d MMM y\n\
dd/MM/y\n\
MMMM y\n\
h\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1} 'at' {0}|{1} 'at' {0}|{1}, {0}|{1}, {0}\n\
yesterday|today|tomorrow\n\
now\n\
last month|next month\n\
last year|next year\n\
{0} second ago|{0} seconds ago\n\
in {0} second|in {0} seconds\n\
{0} minute ago|{0} minutes ago\n\
in {0} minute|in {0} minutes\n\
{0} hour ago|{0} hours ago\n\
in {0} hour|in {0} hours\n\
{0} day ago|{0} days ago\n\
in {0} day|in {0} days\n\
{0} week ago|{0} weeks ago\n\
in {0} week|in {0} weeks\n\
{0} month ago|{0} months ago\n\
in {0} month|in {0} months\n\
{0} year ago|{0} years ago\n\
in {0} year|in {0} years",
);

/// Australian English, `en-AU`.
pub static EN_AU: Language = Language(
    "\
en-AU\n\
Latn\n\
AU\n\
0\n\
.\n\
,\n\
.|,\n\
-\n\
NaN\n\
3331\n\
0%\n\
¤0\n\
AUD$|BRLBRL|CADCAD|CNYCNY|EUREUR|GBPGBP|HKDHKD|ILSILS|INRINR|JPYJPY|KRWKRW|MXNMXN|NZDNZD|PHPPHP|SCRRs|TWDTWD|USDUSD|VNDVND|XAFXAF|XCDXCD|XOFXOF|XPFCFP\n\
one:i = 1 and v = 0\n\
January|February|March|April|May|June|July|August|September|October|November|December\n\
\n\
Jan|Feb|Mar|Apr|May|June|July|Aug|Sept|Oct|Nov|Dec\n\
Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sept|Oct|Nov|Dec\n\
Monday|Tuesday|Wednesday|Thursday|Friday|Saturday|Sunday\n\
\n\
Mon|Tue|Wed|Thu|Fri|Sat|Sun\n\
Mo|Tu|We|Th|Fr|Sa|Su\n\
am|pm\n\
EEEE, d MMMM y\n\
d MMMM y\n\
d MMM y\n\
d/M/yy\n\
MMMM y\n\
h\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1} 'at' {0}|{1} 'at' {0}|{1}, {0}|{1}, {0}\n\
yesterday|today|tomorrow\n\
now\n\
last month|next month\n\
last year|next year\n\
{0} second ago|{0} seconds ago\n\
in {0} second|in {0} seconds\n\
{0} minute ago|{0} minutes ago\n\
in {0} minute|in {0} minutes\n\
{0} hour ago|{0} hours ago\n\
in {0} hour|in {0} hours\n\
{0} day ago|{0} days ago\n\
in {0} day|in {0} days\n\
{0} week ago|{0} weeks ago\n\
in {0} week|in {0} weeks\n\
{0} month ago|{0} months ago\n\
in {0} month|in {0} months\n\
{0} year ago|{0} years ago\n\
in {0} year|in {0} years",
);

/// Canadian English, `en-CA`.
pub static EN_CA: Language = Language(
    "\
en-CA\n\
Latn\n\
CA\n\
0\n\
.\n\
,\n\
.|,\n\
-\n\
NaN\n\
3331\n\
0%\n\
¤0\n\
CAD$|XCGCg\n\
one:i = 1 and v = 0\n\
January|February|March|April|May|June|July|August|September|October|November|December\n\
\n\
Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec\n\
\n\
Monday|Tuesday|Wednesday|Thursday|Friday|Saturday|Sunday\n\
\n\
Mon|Tue|Wed|Thu|Fri|Sat|Sun\n\
Mo|Tu|We|Th|Fr|Sa|Su\n\
a.m.|p.m.\n\
EEEE, MMMM d, y\n\
MMMM d, y\n\
MMM d, y\n\
y-MM-dd\n\
MMMM y\n\
h\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1} 'at' {0}|{1} 'at' {0}|{1}, {0}|{1}, {0}\n\
yesterday|today|tomorrow\n\
now\n\
last month|next month\n\
last year|next year\n\
{0} second ago|{0} seconds ago\n\
in {0} second|in {0} seconds\n\
{0} minute ago|{0} minutes ago\n\
in {0} minute|in {0} minutes\n\
{0} hour ago|{0} hours ago\n\
in {0} hour|in {0} hours\n\
{0} day ago|{0} days ago\n\
in {0} day|in {0} days\n\
{0} week ago|{0} weeks ago\n\
in {0} week|in {0} weeks\n\
{0} month ago|{0} months ago\n\
in {0} month|in {0} months\n\
{0} year ago|{0} years ago\n\
in {0} year|in {0} years",
);

/// British English, `en-GB`.
pub static EN_GB: Language = Language(
    "\
en-GB\n\
Latn\n\
GB\n\
0\n\
.\n\
,\n\
.|,\n\
-\n\
NaN\n\
3331\n\
0%\n\
¤0\n\
\n\
one:i = 1 and v = 0\n\
January|February|March|April|May|June|July|August|September|October|November|December\n\
\n\
Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sept|Oct|Nov|Dec\n\
\n\
Monday|Tuesday|Wednesday|Thursday|Friday|Saturday|Sunday\n\
\n\
Mon|Tue|Wed|Thu|Fri|Sat|Sun\n\
Mo|Tu|We|Th|Fr|Sa|Su\n\
am|pm\n\
EEEE, d MMMM y\n\
d MMMM y\n\
d MMM y\n\
dd/MM/y\n\
MMMM y\n\
H\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1} 'at' {0}|{1} 'at' {0}|{1}, {0}|{1}, {0}\n\
yesterday|today|tomorrow\n\
now\n\
last month|next month\n\
last year|next year\n\
{0} second ago|{0} seconds ago\n\
in {0} second|in {0} seconds\n\
{0} minute ago|{0} minutes ago\n\
in {0} minute|in {0} minutes\n\
{0} hour ago|{0} hours ago\n\
in {0} hour|in {0} hours\n\
{0} day ago|{0} days ago\n\
in {0} day|in {0} days\n\
{0} week ago|{0} weeks ago\n\
in {0} week|in {0} weeks\n\
{0} month ago|{0} months ago\n\
in {0} month|in {0} months\n\
{0} year ago|{0} years ago\n\
in {0} year|in {0} years",
);

/// English for India, `en-IN`.
pub static EN_IN: Language = Language(
    "\
en-IN\n\
Latn\n\
IN\n\
0\n\
.\n\
,\n\
.|,\n\
-\n\
NaN\n\
2221\n\
0%\n\
¤0\n\
USD$\n\
one:i = 1 and v = 0\n\
January|February|March|April|May|June|July|August|September|October|November|December\n\
\n\
Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sept|Oct|Nov|Dec\n\
\n\
Monday|Tuesday|Wednesday|Thursday|Friday|Saturday|Sunday\n\
\n\
Mon|Tue|Wed|Thu|Fri|Sat|Sun\n\
Mo|Tu|We|Th|Fr|Sa|Su\n\
am|pm\n\
EEEE, d MMMM y\n\
d MMMM y\n\
d MMM y\n\
dd/MM/yy\n\
MMMM y\n\
h\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1} 'at' {0}|{1} 'at' {0}|{1}, {0}|{1}, {0}\n\
yesterday|today|tomorrow\n\
now\n\
last month|next month\n\
last year|next year\n\
{0} second ago|{0} seconds ago\n\
in {0} second|in {0} seconds\n\
{0} minute ago|{0} minutes ago\n\
in {0} minute|in {0} minutes\n\
{0} hour ago|{0} hours ago\n\
in {0} hour|in {0} hours\n\
{0} day ago|{0} days ago\n\
in {0} day|in {0} days\n\
{0} week ago|{0} weeks ago\n\
in {0} week|in {0} weeks\n\
{0} month ago|{0} months ago\n\
in {0} month|in {0} months\n\
{0} year ago|{0} years ago\n\
in {0} year|in {0} years",
);

/// Spanish, `es`.
pub static ES: Language = Language(
    "\
es\n\
Latn\n\
ES\n\
0\n\
,\n\
.\n\
,|.\n\
-\n\
NaN\n\
3332\n\
0\u{a0}%\n\
0\u{a0}¤\n\
AUDAUD|BRLBRL|CADCAD|CNYCNY|ESP₧|GBPGBP|HKDHKD|ILSILS|INRINR|JPYJPY|KRWKRW|MXNMXN|NZDNZD|PHPPHP|THB฿|TWDTWD|XAFXAF|XCDXCD|XOFXOF\n\
one:n = 1|many:e = 0 and i != 0 and i % 1000000 = 0 and v = 0 or e != 0..5\n\
enero|febrero|marzo|abril|mayo|junio|julio|agosto|septiembre|octubre|noviembre|diciembre\n\
\n\
ene|feb|mar|abr|may|jun|jul|ago|sept|oct|nov|dic\n\
\n\
lunes|martes|miércoles|jueves|viernes|sábado|domingo\n\
\n\
lun|mar|mié|jue|vie|sáb|dom\n\
LU|MA|MI|JU|VI|SA|DO\n\
a.\u{202f}m.|p.\u{202f}m.\n\
EEEE, d 'de' MMMM 'de' y\n\
d 'de' MMMM 'de' y\n\
d MMM y\n\
d/M/yy\n\
MMMM 'de' y\n\
H\n\
h:mm\u{202f}a\n\
H:mm\n\
{1}, {0}|{1} 'a' 'las' {0}|{1}, {0}|{1}, {0}\n\
ayer|hoy|mañana\n\
ahora\n\
el mes pasado|el próximo mes\n\
el año pasado|el próximo año\n\
hace {0} segundo|hace {0} segundos|hace {0} segundos\n\
dentro de {0} segundo|dentro de {0} segundos|dentro de {0} segundos\n\
hace {0} minuto|hace {0} minutos|hace {0} minutos\n\
dentro de {0} minuto|dentro de {0} minutos|dentro de {0} minutos\n\
hace {0} hora|hace {0} horas|hace {0} horas\n\
dentro de {0} hora|dentro de {0} horas|dentro de {0} horas\n\
hace {0} día|hace {0} días|hace {0} días\n\
dentro de {0} día|dentro de {0} días|dentro de {0} días\n\
hace {0} semana|hace {0} semanas|hace {0} semanas\n\
dentro de {0} semana|dentro de {0} semanas|dentro de {0} semanas\n\
hace {0} mes|hace {0} meses|hace {0} meses\n\
dentro de {0} mes|dentro de {0} meses|dentro de {0} meses\n\
hace {0} año|hace {0} años|hace {0} años\n\
dentro de {0} año|dentro de {0} años|dentro de {0} años",
);

/// Latin American Spanish, `es-419`.
pub static ES_419: Language = Language(
    "\
es-419\n\
Latn\n\
419\n\
0\n\
.\n\
,\n\
.|,\n\
-\n\
NaN\n\
3331\n\
0%\n\
¤0\n\
AUDAUD|BRLBRL|CADCAD|CNYCNY|ESP₧|EUREUR|GBPGBP|HKDHKD|ILSILS|INRINR|JPYJPY|KRWKRW|MXNMXN|NZDNZD|PHPPHP|TWDTWD|USDUSD|VNDVND|XAFXAF|XCDXCD|XOFXOF\n\
one:n = 1|many:e = 0 and i != 0 and i % 1000000 = 0 and v = 0 or e != 0..5\n\
enero|febrero|marzo|abril|mayo|junio|julio|agosto|septiembre|octubre|noviembre|diciembre\n\
\n\
ene|feb|mar|abr|may|jun|jul|ago|sept|oct|nov|dic\n\
\n\
lunes|martes|miércoles|jueves|viernes|sábado|domingo\n\
\n\
lun|mar|mié|jue|vie|sáb|dom\n\
LU|MA|MI|JU|VI|SA|DO\n\
a.m.|p.m.\n\
EEEE, d 'de' MMMM 'de' y\n\
d 'de' MMMM 'de' y\n\
d MMM y\n\
d/M/yy\n\
MMMM 'de' y\n\
h\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1}, {0}|{1} 'a' 'las' {0}|{1}, {0}|{1}, {0}\n\
ayer|hoy|mañana\n\
ahora\n\
el mes pasado|el próximo mes\n\
el año pasado|el próximo año\n\
hace {0} segundo|hace {0} segundos|hace {0} segundos\n\
dentro de {0} segundo|dentro de {0} segundos|dentro de {0} segundos\n\
hace {0} minuto|hace {0} minutos|hace {0} minutos\n\
dentro de {0} minuto|dentro de {0} minutos|dentro de {0} minutos\n\
hace {0} hora|hace {0} horas|hace {0} horas\n\
dentro de {0} hora|dentro de {0} horas|dentro de {0} horas\n\
hace {0} día|hace {0} días|hace {0} días\n\
dentro de {0} día|dentro de {0} días|dentro de {0} días\n\
hace {0} semana|hace {0} semanas|hace {0} semanas\n\
dentro de {0} semana|dentro de {0} semanas|dentro de {0} semanas\n\
hace {0} mes|hace {0} meses|hace {0} meses\n\
dentro de {0} mes|dentro de {0} meses|dentro de {0} meses\n\
hace {0} año|hace {0} años|hace {0} años\n\
dentro de {0} año|dentro de {0} años|dentro de {0} años",
);

/// Mexican Spanish, `es-MX`.
pub static ES_MX: Language = Language(
    "\
es-MX\n\
Latn\n\
MX\n\
0\n\
.\n\
,\n\
.|,\n\
-\n\
NaN\n\
3331\n\
0%\n\
¤0\n\
AUDAUD|BRLBRL|CADCAD|CNYCNY|ESP₧|EUREUR|GBPGBP|HKDHKD|ILSILS|INRINR|JPYJPY|KRWKRW|MROMRU|MRUUM|MXN$|NZDNZD|PHPPHP|TWDTWD|USDUSD|VNDVND|XAFXAF|XCDXCD|XOFXOF\n\
one:n = 1|many:e = 0 and i != 0 and i % 1000000 = 0 and v = 0 or e != 0..5\n\
enero|febrero|marzo|abril|mayo|junio|julio|agosto|septiembre|octubre|noviembre|diciembre\n\
\n\
ene|feb|mar|abr|may|jun|jul|ago|sep|oct|nov|dic\n\
\n\
lunes|martes|miércoles|jueves|viernes|sábado|domingo\n\
\n\
lun|mar|mié|jue|vie|sáb|dom\n\
LU|MA|MI|JU|VI|SA|DO\n\
a.m.|p.m.\n\
EEEE, d 'de' MMMM 'de' y\n\
d 'de' MMMM 'de' y\n\
d MMM y\n\
dd/MM/yy\n\
MMMM 'de' y\n\
h\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1}, {0}|{1} 'a' 'las' {0}|{1}, {0}|{1}, {0}\n\
ayer|hoy|mañana\n\
ahora\n\
el mes pasado|el mes próximo\n\
el año pasado|el año próximo\n\
hace {0} segundo|hace {0} segundos|hace {0} segundos\n\
dentro de {0} segundo|dentro de {0} segundos|dentro de {0} segundos\n\
hace {0} minuto|hace {0} minutos|hace {0} minutos\n\
dentro de {0} minuto|dentro de {0} minutos|dentro de {0} minutos\n\
hace {0} hora|hace {0} horas|hace {0} horas\n\
dentro de {0} hora|dentro de {0} horas|dentro de {0} horas\n\
hace {0} día|hace {0} días|hace {0} días\n\
dentro de {0} día|dentro de {0} días|dentro de {0} días\n\
hace {0} semana|hace {0} semanas|hace {0} semanas\n\
dentro de {0} semana|dentro de {0} semanas|dentro de {0} semanas\n\
hace {0} mes|hace {0} meses|hace {0} meses\n\
en {0} mes|en {0} meses|en {0} meses\n\
hace {0} año|hace {0} años|hace {0} años\n\
dentro de {0} año|dentro de {0} años|dentro de {0} años",
);

/// Estonian, `et`.
pub static ET: Language = Language(
    "\
et\n\
Latn\n\
EE\n\
0\n\
,\n\
\u{a0}\n\
,|\u{a0}\n\
−\n\
NaN\n\
3332\n\
0%\n\
0\u{a0}¤\n\
AUDAU$|EEKkr|JPY¥|PHPPHP|THB฿|USD$\n\
one:i = 1 and v = 0\n\
jaanuar|veebruar|märts|aprill|mai|juuni|juuli|august|september|oktoober|november|detsember\n\
\n\
jaan|veebr|märts|apr|mai|juuni|juuli|aug|sept|okt|nov|dets\n\
\n\
esmaspäev|teisipäev|kolmapäev|neljapäev|reede|laupäev|pühapäev\n\
\n\
E|T|K|N|R|L|P\n\
E|T|K|N|R|L|P\n\
AM|PM\n\
EEEE, d. MMMM y\n\
d. MMMM y\n\
d. MMM y\n\
dd.MM.yy\n\
MMMM y\n\
H\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1}, 'kell' {0}|{1}, 'kell' {0}|{1}, {0}|{1}, {0}\n\
eile|täna|homme\n\
nüüd\n\
eelmine kuu|järgmine kuu\n\
eelmine aasta|järgmine aasta\n\
{0} sekundi eest\n\
{0} sekundi pärast\n\
{0} minuti eest\n\
{0} minuti pärast\n\
{0} tunni eest\n\
{0} tunni pärast\n\
{0} päeva eest\n\
{0} päeva pärast\n\
{0} nädala eest\n\
{0} nädala pärast\n\
{0} kuu eest\n\
{0} kuu pärast\n\
{0} aasta eest\n\
{0} aasta pärast",
);

/// Basque, `eu`.
pub static EU: Language = Language(
    "\
eu\n\
Latn\n\
ES\n\
0\n\
,\n\
.\n\
,|.\n\
−\n\
NaN\n\
3331\n\
%\u{a0}0\n\
0\u{a0}¤\n\
ESP₧|PHPPHP|THB฿\n\
one:n = 1\n\
urtarrila|otsaila|martxoa|apirila|maiatza|ekaina|uztaila|abuztua|iraila|urria|azaroa|abendua\n\
\n\
urt.|ots.|mar.|api.|mai.|eka.|uzt.|abu.|ira.|urr.|aza.|abe.\n\
\n\
astelehena|asteartea|asteazkena|osteguna|ostirala|larunbata|igandea\n\
\n\
al.|ar.|az.|og.|or.|lr.|ig.\n\
al.|ar.|az.|og.|or.|lr.|ig.\n\
AM|PM\n\
y('e')'ko' MMMM'ren' d('a'), EEEE\n\
y('e')'ko' MMMM'ren' d('a')\n\
y('e')'ko' MMM d('a')\n\
yy/M/d\n\
y('e')'ko' MMMM\n\
H\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1} ({0})|{1} ({0})|{1} ({0})|{1} ({0})\n\
atzo|gaur|bihar\n\
orain\n\
aurreko hilabetean|hurrengo hilabetean\n\
iaz|hurrengo urtean\n\
duela {0} segundo\n\
{0} segundo barru\n\
duela {0} minutu\n\
{0} minutu barru\n\
duela {0} ordu\n\
{0} ordu barru\n\
duela {0} egun\n\
{0} egun barru\n\
duela {0} aste\n\
{0} aste barru\n\
duela {0} hilabete\n\
{0} hilabete barru\n\
duela {0} urte\n\
{0} urte barru",
);

/// Persian, `fa`.
pub static FA: Language = Language(
    "\
fa\n\
Arab\n\
IR\n\
۰\n\
٫\n\
٬\n\
٫|٬\n\
\u{200e}−\n\
ناعدد\n\
3331\n\
0٪\n\
\u{200e}¤0\n\
AFN؋|CAD$CA|CNY¥CN|HKD$HK|IRRریال|JPY¥|MXN$MX|NZD$NZ|PHPPHP|THB฿|USD$|XCD$EC|XOFفرانک\u{202f}CFA\n\
one:i = 0 or n = 1\n\
ژانویهٔ|فوریهٔ|مارس|آوریل|مهٔ|ژوئن|ژوئیهٔ|اوت|سپتامبر|اکتبر|نوامبر|دسامبر\n\
ژانویه|فوریه|مارس|آوریل|مه|ژوئن|ژوئیه|اوت|سپتامبر|اکتبر|نوامبر|دسامبر\n\
ژانویه|فوریه|مارس|آوریل|مه|ژوئن|ژوئیه|اوت|سپتامبر|اکتبر|نوامبر|دسامبر\n\
\n\
دوشنبه|سه\u{200c}شنبه|چهارشنبه|پنجشنبه|جمعه|شنبه|یکشنبه\n\
\n\
دوشنبه|سه\u{200c}شنبه|چهارشنبه|پنجشنبه|جمعه|شنبه|یکشنبه\n\
۲ش|۳ش|۴ش|۵ش|ج|ش|۱ش\n\
ق.ظ.|ب.ظ.\n\
EEEE d MMMM y\n\
d MMMM y\n\
d MMM y\n\
y/M/d\n\
MMMM y\n\
H\n\
h:mm a\n\
H:mm\n\
{1} ساعت {0}|{1} ساعت {0}|{1}، {0}|{1}, {0}\n\
دیروز|امروز|فردا\n\
اکنون\n\
ماه گذشته|ماه آینده\n\
سال گذشته|سال آینده\n\
{0} ثانیه پیش\n\
{0} ثانیه بعد\n\
{0} دقیقه پیش\n\
{0} دقیقه بعد\n\
{0} ساعت پیش\n\
{0} ساعت بعد\n\
{0} روز پیش\n\
{0} روز دیگر\n\
{0} هفته پیش\n\
{0} هفته بعد\n\
{0} ماه پیش\n\
{0} ماه بعد\n\
{0} سال پیش\n\
{0} سال بعد",
);

/// Finnish, `fi`.
pub static FI: Language = Language(
    "\
fi\n\
Latn\n\
FI\n\
0\n\
,\n\
\u{a0}\n\
,|\u{a0}\n\
−\n\
epäluku\n\
3331\n\
0\u{a0}%\n\
0\u{a0}¤\n\
AUDAUD|BRLBRL|CADCAD|CNYCNY|FIMmk|HKDHKD|ILSILS|INRINR|JPY¥|KRWKRW|MXNMXN|NZDNZD|PHPPHP|TWDTWD|USD$|VNDVND|XCDXCD|XPFXPF\n\
one:i = 1 and v = 0\n\
tammikuuta|helmikuuta|maaliskuuta|huhtikuuta|toukokuuta|kesäkuuta|heinäkuuta|elokuuta|syyskuuta|lokakuuta|marraskuuta|joulukuuta\n\
tammikuu|helmikuu|maaliskuu|huhtikuu|toukokuu|kesäkuu|heinäkuu|elokuu|syyskuu|lokakuu|marraskuu|joulukuu\n\
tammi|helmi|maalis|huhti|touko|kesä|heinä|elo|syys|loka|marras|joulu\n\
\n\
maanantaina|tiistaina|keskiviikkona|torstaina|perjantaina|lauantaina|sunnuntaina\n\
maanantai|tiistai|keskiviikko|torstai|perjantai|lauantai|sunnuntai\n\
ma|ti|ke|to|pe|la|su\n\
ma|ti|ke|to|pe|la|su\n\
ap.|ip.\n\
cccc d. MMMM y\n\
d. MMMM y\n\
d.M.y\n\
d.M.y\n\
LLLL y\n\
H\n\
h.mm\u{202f}a\n\
H.mm\n\
{1} 'klo' {0}|{1} 'klo' {0}|{1} 'klo' {0}|{1} 'klo' {0}\n\
eilen|tänään|huomenna\n\
nyt\n\
viime kuussa|ensi kuussa\n\
viime vuonna|ensi vuonna\n\
{0} sekunti sitten|{0} sekuntia sitten\n\
{0} sekunnin päästä\n\
{0} minuutti sitten|{0} minuuttia sitten\n\
{0} minuutin päästä\n\
{0} tunti sitten|{0} tuntia sitten\n\
{0} tunnin päästä\n\
{0} päivä sitten|{0} päivää sitten\n\
{0} päivän päästä\n\
{0} viikko sitten|{0} viikkoa sitten\n\
{0} viikon päästä\n\
{0} kuukausi sitten|{0} kuukautta sitten\n\
{0} kuukauden päästä\n\
{0} vuosi sitten|{0} vuotta sitten\n\
{0} vuoden päästä",
);

/// Filipino, `fil`.
pub static FIL: Language = Language(
    "\
fil\n\
Latn\n\
PH\n\
0\n\
.\n\
,\n\
.|,\n\
-\n\
NaN\n\
3331\n\
0%\n\
¤0\n\
JPY¥|THB฿|USD$\n\
one:v = 0 and i = 1,2,3 or v = 0 and i % 10 != 4,6,9 or v != 0 and f % 10 != 4,6,9\n\
Enero|Pebrero|Marso|Abril|Mayo|Hunyo|Hulyo|Agosto|Setyembre|Oktubre|Nobyembre|Disyembre\n\
\n\
Ene|Peb|Mar|Abr|May|Hun|Hul|Ago|Set|Okt|Nob|Dis\n\
\n\
Lunes|Martes|Miyerkules|Huwebes|Biyernes|Sabado|Linggo\n\
\n\
Lun|Mar|Miy|Huw|Biy|Sab|Lin\n\
Lun|Mar|Miy|Huw|Biy|Sab|Lin\n\
AM|PM\n\
EEEE, MMMM d, y\n\
MMMM d, y\n\
MMM d, y\n\
M/d/yy\n\
MMMM y\n\
h\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1} 'nang' {0}|{1} 'nang' {0}|{1}, {0}|{1}, {0}\n\
kahapon|ngayong araw|bukas\n\
ngayon\n\
nakaraang buwan|susunod na buwan\n\
nakaraang taon|susunod na taon\n\
{0} segundo ang nakalipas\n\
sa {0} segundo\n\
{0} minuto ang nakalipas\n\
sa {0} minuto\n\
{0} oras ang nakalipas\n\
sa {0} oras\n\
{0} araw ang nakalipas\n\
sa {0} araw\n\
{0} linggo ang nakalipas\n\
sa {0} linggo\n\
{0} buwan ang nakalipas\n\
sa {0} buwan\n\
{0} taon ang nakalipas\n\
sa {0} taon",
);

/// French, `fr`.
pub static FR: Language = Language(
    "\
fr\n\
Latn\n\
FR\n\
0\n\
,\n\
\u{202f}\n\
,|\u{202f}\n\
-\n\
NaN\n\
3331\n\
0\u{a0}%\n\
0\u{a0}¤\n\
ARS$AR|AUD$AU|BEFFB|BMD$BM|BND$BN|BZD$BZ|CAD$CA|CLP$CL|CNYCNY|COP$CO|CYP£CY|FJD$FJ|FKP£FK|FRFF|GBP£GB|GIP£GI|HKDHKD|IEP£IE|ILP£IL|ITL₤IT|JPYJPY|LBP£LB|MTP£MT|MXN$MX|NAD$NA|NZD$NZ|PHPPHP|RHD$RH|SBD$SB|SGD$SG|SRD$SR|TTD$TT|TWDTWD|USD$US|UYU$UY|WST$WS|XCDXCD|XPFFCFP\n\
one:i = 0,1|many:e = 0 and i != 0 and i % 1000000 = 0 and v = 0 or e != 0..5\n\
janvier|février|mars|avril|mai|juin|juillet|août|septembre|octobre|novembre|décembre\n\
\n\
janv.|févr.|mars|avr.|mai|juin|juil.|août|sept.|oct.|nov.|déc.\n\
\n\
lundi|mardi|mercredi|jeudi|vendredi|samedi|dimanche\n\
\n\
lun.|mar.|mer.|jeu.|ven.|sam.|dim.\n\
lu|ma|me|je|ve|sa|di\n\
AM|PM\n\
EEEE d MMMM y\n\
d MMMM y\n\
d MMM y\n\
dd/MM/y\n\
MMMM y\n\
H\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1} 'à' {0}|{1} 'à' {0}|{1}, {0}|{1} {0}\n\
hier|aujourd’hui|demain\n\
maintenant\n\
le mois dernier|le mois prochain\n\
l’année dernière|l’année prochaine\n\
il y a {0} seconde|il y a {0} secondes|il y a {0} secondes\n\
dans {0} seconde|dans {0} secondes|dans {0} secondes\n\
il y a {0} minute|il y a {0} minutes|il y a {0} minutes\n\
dans {0} minute|dans {0} minutes|dans {0} minutes\n\
il y a {0} heure|il y a {0} heures|il y a {0} heures\n\
dans {0} heure|dans {0} heures|dans {0} heures\n\
il y a {0} jour|il y a {0} jours|il y a {0} jours\n\
dans {0} jour|dans {0} jours|dans {0} jours\n\
il y a {0} semaine|il y a {0} semaines|il y a {0} semaines\n\
dans {0} semaine|dans {0} semaines|dans {0} semaines\n\
il y a {0} mois\n\
dans {0} mois\n\
il y a {0} an|il y a {0} ans|il y a {0} ans\n\
dans {0} an|dans {0} ans|dans {0} ans",
);

/// Canadian French, `fr-CA`.
pub static FR_CA: Language = Language(
    "\
fr-CA\n\
Latn\n\
CA\n\
0\n\
,\n\
\u{a0}\n\
,|\u{a0}\n\
-\n\
NaN\n\
3331\n\
0\u{a0}%\n\
0\u{a0}¤\n\
AUD$\u{a0}AU|BEFFB|CAD$|CYP£CY|FRFF|HKD$\u{a0}HK|IEP£IE|ILP£IL|ILSILS|INRINR|ITL₤IT|JPY¥|KRWKRW|MTP£MT|MXNMXN|NZD$\u{a0}NZ|PHPPHP|RHD$RH|SGD$\u{a0}SG|TWDTWD|USD$\u{a0}US|VNDVND|XAFXAF|XCDXCD|XOFXOF|XPFXPF\n\
one:i = 0,1|many:e = 0 and i != 0 and i % 1000000 = 0 and v = 0 or e != 0..5\n\
janvier|février|mars|avril|mai|juin|juillet|août|septembre|octobre|novembre|décembre\n\
\n\
janv.|févr.|mars|avr.|mai|juin|juill.|août|sept.|oct.|nov.|déc.\n\
\n\
lundi|mardi|mercredi|jeudi|vendredi|samedi|dimanche\n\
\n\
lun.|mar.|mer.|jeu.|ven.|sam.|dim.\n\
lu|ma|me|je|ve|sa|di\n\
a.m.|p.m.\n\
EEEE d MMMM y\n\
d MMMM y\n\
d MMM y\n\
y-MM-dd\n\
MMMM y\n\
h\n\
HH 'h' mm\n\
HH 'h' mm\n\
{1} 'à' {0}|{1} 'à' {0}|{1}, {0}|{1} {0}\n\
hier|aujourd’hui|demain\n\
maintenant\n\
le mois dernier|le mois prochain\n\
l’année dernière|l’année prochaine\n\
il y a {0} seconde|il y a {0} secondes|il y a {0} secondes\n\
dans {0} seconde|dans {0} secondes|dans {0} secondes\n\
il y a {0} minute|il y a {0} minutes|il y a {0} minutes\n\
dans {0} minute|dans {0} minutes|dans {0} minutes\n\
il y a {0} heure|il y a {0} heures|il y a {0} heures\n\
dans {0} heure|dans {0} heures|dans {0} heures\n\
il y a {0} jour|il y a {0} jours|il y a {0} jours\n\
dans {0} jour|dans {0} jours|dans {0} jours\n\
il y a {0} semaine|il y a {0} semaines|il y a {0} semaines\n\
dans {0} semaine|dans {0} semaines|dans {0} semaines\n\
il y a {0} mois\n\
dans {0} mois\n\
il y a {0} an|il y a {0} ans|il y a {0} ans\n\
dans {0} an|dans {0} ans|dans {0} ans",
);

/// Swiss French, `fr-CH`.
pub static FR_CH: Language = Language(
    "\
fr-CH\n\
Latn\n\
CH\n\
0\n\
,\n\
'\n\
.|'\n\
-\n\
NaN\n\
3331\n\
0%\n\
0\u{a0}¤\n\
ARS$AR|AUD$AU|BEFFB|BMD$BM|BND$BN|BZD$BZ|CAD$CA|CLP$CL|CNYCNY|COP$CO|CYP£CY|FJD$FJ|FKP£FK|FRFF|GBP£GB|GIP£GI|HKDHKD|IEP£IE|ILP£IL|ITL₤IT|JPYJPY|LBP£LB|MTP£MT|MXN$MX|NAD$NA|NZD$NZ|PHPPHP|RHD$RH|SBD$SB|SGD$SG|SRD$SR|TTD$TT|TWDTWD|USD$US|UYU$UY|WST$WS|XCDXCD|XPFFCFP\n\
one:i = 0,1|many:e = 0 and i != 0 and i % 1000000 = 0 and v = 0 or e != 0..5\n\
janvier|février|mars|avril|mai|juin|juillet|août|septembre|octobre|novembre|décembre\n\
\n\
janv.|févr.|mars|avr.|mai|juin|juil.|août|sept.|oct.|nov.|déc.\n\
\n\
lundi|mardi|mercredi|jeudi|vendredi|samedi|dimanche\n\
\n\
lun.|mar.|mer.|jeu.|ven.|sam.|dim.\n\
lu|ma|me|je|ve|sa|di\n\
AM|PM\n\
EEEE, d MMMM y\n\
d MMMM y\n\
d MMM y\n\
dd.MM.yy\n\
MMMM y\n\
H\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1} 'à' {0}|{1} 'à' {0}|{1}, {0}|{1} {0}\n\
hier|aujourd’hui|demain\n\
maintenant\n\
le mois dernier|le mois prochain\n\
l’année dernière|l’année prochaine\n\
il y a {0} seconde|il y a {0} secondes|il y a {0} secondes\n\
dans {0} seconde|dans {0} secondes|dans {0} secondes\n\
il y a {0} minute|il y a {0} minutes|il y a {0} minutes\n\
dans {0} minute|dans {0} minutes|dans {0} minutes\n\
il y a {0} heure|il y a {0} heures|il y a {0} heures\n\
dans {0} heure|dans {0} heures|dans {0} heures\n\
il y a {0} jour|il y a {0} jours|il y a {0} jours\n\
dans {0} jour|dans {0} jours|dans {0} jours\n\
il y a {0} semaine|il y a {0} semaines|il y a {0} semaines\n\
dans {0} semaine|dans {0} semaines|dans {0} semaines\n\
il y a {0} mois\n\
dans {0} mois\n\
il y a {0} an|il y a {0} ans|il y a {0} ans\n\
dans {0} an|dans {0} ans|dans {0} ans",
);

/// Irish, `ga`.
pub static GA: Language = Language(
    "\
ga\n\
Latn\n\
IE\n\
0\n\
.\n\
,\n\
.|,\n\
-\n\
Nuimh\n\
3331\n\
0%\n\
¤0\n\
JPY¥|THB฿|USD$\n\
one:n = 1|two:n = 2|few:n = 3..6|many:n = 7..10\n\
Eanáir|Feabhra|Márta|Aibreán|Bealtaine|Meitheamh|Iúil|Lúnasa|Meán Fómhair|Deireadh Fómhair|Samhain|Nollaig\n\
\n\
Ean|Feabh|Márta|Aib|Beal|Meith|Iúil|Lún|MFómh|DFómh|Samh|Noll\n\
\n\
Dé Luain|Dé Máirt|Dé Céadaoin|Déardaoin|Dé hAoine|Dé Sathairn|Dé Domhnaigh\n\
\n\
Luan|Máirt|Céad|Déar|Aoine|Sath|Domh\n\
Lu|Má|Cé|Dé|Ao|Sa|Do\n\
r.n.|i.n.\n\
EEEE d MMMM y\n\
d MMMM y\n\
d MMM y\n\
d/M/yy\n\
MMMM y\n\
H\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1} 'ag' {0}|{1} 'ag' {0}|{1}, {0}|{1}, {0}\n\
inné|inniu|amárach\n\
anois\n\
an mhí seo caite|an mhí seo chugainn\n\
anuraidh|an bhliain seo chugainn\n\
{0} soicind ó shin|{0} shoicind ó shin|{0} shoicind ó shin|{0} soicind ó shin|{0} soicind ó shin\n\
i gceann {0} soicind|i gceann {0} shoicind|i gceann {0} shoicind|i gceann {0} soicind|i gceann {0} soicind\n\
{0} nóiméad ó shin\n\
i gceann {0} nóiméad\n\
{0} uair an chloig ó shin|{0} uair an chloig ó shin|{0} uair an chloig ó shin|{0} n-uair an chloig ó shin|{0} uair an chloig ó shin\n\
i gceann {0} uair an chloig|i gceann {0} uair an chloig|i gceann {0} uair an chloig|i gceann {0} n-uair an chloig|i gceann {0} uair an chloig\n\
{0} lá ó shin\n\
i gceann {0} lá\n\
{0} seachtain ó shin|{0} sheachtain ó shin|{0} seachtaine ó shin|{0} seachtaine ó shin|{0} seachtain ó shin\n\
i gceann {0} seachtaine|i gceann {0} sheachtain|i gceann {0} seachtaine|i gceann {0} seachtaine|i gceann {0} seachtain\n\
{0} mhí ó shin|{0} mhí ó shin|{0} mhí ó shin|{0} mí ó shin|{0} mí ó shin\n\
i gceann {0} mhí|i gceann {0} mhí|i gceann {0} mhí|i gceann {0} mí|i gceann {0} mí\n\
{0} bhliain ó shin|{0} bhliain ó shin|{0} bliana ó shin|{0} mbliana ó shin|{0} bliain ó shin\n\
i gceann {0} bliana|i gceann {0} bhliain|i gceann {0} bliana|i gceann {0} mbliana|i gceann {0} bliain",
);

/// Galician, `gl`.
pub static GL: Language = Language(
    "\
gl\n\
Latn\n\
ES\n\
0\n\
,\n\
.\n\
,|.\n\
-\n\
NaN\n\
3331\n\
0\u{a0}%\n\
0\u{a0}¤\n\
ESP₧|MXN$MX|PHPPHP|THB฿|USD$|XCDXCD|XCGƒ\n\
one:i = 1 and v = 0\n\
xaneiro|febreiro|marzo|abril|maio|xuño|xullo|agosto|setembro|outubro|novembro|decembro\n\
\n\
xan.|feb.|mar.|abr.|maio|xuño|xul.|ago.|set.|out.|nov.|dec.\n\
\n\
luns|martes|mércores|xoves|venres|sábado|domingo\n\
\n\
luns|mar.|mér.|xov.|ven.|sáb.|dom.\n\
lu.|ma.|mé.|xo.|ve.|sá.|do.\n\
a.m.|p.m.\n\
EEEE, d 'de' MMMM 'de' y\n\
d 'de' MMMM 'de' y\n\
d 'de' MMM 'de' y\n\
dd/MM/yy\n\
MMMM 'de' y\n\
H\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1}, {0}|{1}, {0}|{1}, {0}|{1}, {0}\n\
onte|hoxe|mañá\n\
agora\n\
o mes pasado|o próximo mes\n\
o ano pasado|o próximo ano\n\
hai {0} segundo|hai {0} segundos\n\
en {0} segundo|en {0} segundos\n\
hai {0} minuto|hai {0} minutos\n\
en {0} minuto|en {0} minutos\n\
hai {0} hora|hai {0} horas\n\
en {0} hora|en {0} horas\n\
hai {0} día|hai {0} días\n\
en {0} día|en {0} días\n\
hai {0} semana|hai {0} semanas\n\
en {0} semana|en {0} semanas\n\
hai {0} mes|hai {0} meses\n\
en {0} mes|en {0} meses\n\
hai {0} ano|hai {0} anos\n\
en {0} ano|en {0} anos",
);

/// Gujarati, `gu`.
pub static GU: Language = Language(
    "\
gu\n\
Gujr\n\
IN\n\
0\n\
.\n\
,\n\
.|,\n\
-\n\
NaN\n\
2221\n\
0%\n\
¤0\n\
PHPPHP|THB฿\n\
one:i = 0 or n = 1\n\
જાન્યુઆરી|ફેબ્રુઆરી|માર્ચ|એપ્રિલ|મે|જૂન|જુલાઈ|ઑગસ્ટ|સપ્ટેમ્બર|ઑક્ટોબર|નવેમ્બર|ડિસેમ્બર\n\
\n\
જાન્યુ|ફેબ્રુ|માર્ચ|એપ્રિલ|મે|જૂન|જુલાઈ|ઑગસ્ટ|સપ્ટે|ઑક્ટો|નવે|ડિસે\n\
\n\
સોમવાર|મંગળવાર|બુધવાર|ગુરુવાર|શુક્રવાર|શનિવાર|રવિવાર\n\
\n\
સોમ|મંગળ|બુધ|ગુરુ|શુક્ર|શનિ|રવિ\n\
સો|મં|બુ|ગુ|શુ|શ|ર\n\
AM|PM\n\
EEEE, d MMMM, y\n\
d MMMM, y\n\
d MMM, y\n\
d/M/yy\n\
MMMM y\n\
h\n\
hh:mm a\n\
HH:mm\n\
{1} {0}|{1} {0}|{1} {0}|{1} {0}\n\
ગઈકાલે|આજે|આવતીકાલે\n\
હમણાં\n\
ગયા મહિને|આવતા મહિને\n\
ગયા વર્ષે|આવતા વર્ષે\n\
{0} સેકંડ પહેલાં\n\
{0} સેકંડમાં\n\
{0} મિનિટ પહેલાં\n\
{0} મિનિટમાં\n\
{0} કલાક પહેલાં\n\
{0} કલાકમાં\n\
{0} દિવસ પહેલાં\n\
{0} દિવસમાં\n\
{0} અઠવાડિયા પહેલાં\n\
{0} અઠવાડિયામાં\n\
{0} મહિના પહેલાં\n\
{0} મહિનામાં\n\
{0} વર્ષ પહેલાં\n\
{0} વર્ષમાં",
);

/// Hebrew, `he`.
pub static HE: Language = Language(
    "\
he\n\
Hebr\n\
IL\n\
0\n\
.\n\
,\n\
.|,\n\
\u{200e}-\n\
NaN\n\
3331\n\
0%\n\
\u{200f}0\u{a0}\u{200f}¤;\u{200f}-0\u{a0}\u{200f}¤\n\
CNY\u{200e}CN¥\u{200e}|ILPל״י|JPY¥|PHPPHP|THB฿|USD$\n\
one:i = 1 and v = 0 or i = 0 and v != 0|two:i = 2 and v = 0\n\
ינואר|פברואר|מרץ|אפריל|מאי|יוני|יולי|אוגוסט|ספטמבר|אוקטובר|נובמבר|דצמבר\n\
\n\
ינו׳|פבר׳|מרץ|אפר׳|מאי|יוני|יולי|אוג׳|ספט׳|אוק׳|נוב׳|דצמ׳\n\
\n\
יום שני|יום שלישי|יום רביעי|יום חמישי|יום שישי|יום שבת|יום ראשון\n\
\n\
יום ב׳|יום ג׳|יום ד׳|יום ה׳|יום ו׳|שבת|יום א׳\n\
ב׳|ג׳|ד׳|ה׳|ו׳|ש׳|א׳\n\
AM|PM\n\
EEEE, d בMMMM y\n\
d בMMMM y\n\
d בMMM y\n\
d.M.y\n\
MMMM y\n\
H\n\
h:mm a\n\
H:mm\n\
{1} בשעה {0}|{1} בשעה {0}|{1}, {0}|{1}, {0}\n\
אתמול|היום|מחר\n\
עכשיו\n\
החודש שעבר|החודש הבא\n\
השנה שעברה|השנה הבאה\n\
לפני שנייה|לפני שתי שניות|לפני {0} שניות\n\
בעוד שנייה ({0})|בעוד שתי שניות|בעוד {0} שניות\n\
לפני דקה ({0})|לפני {0} דקות|לפני {0} דקות\n\
בעוד דקה ({0})|בעוד {0} דקות|בעוד {0} דקות\n\
לפני שעה ({0})|לפני שעתיים ({0})|לפני {0} שעות\n\
בעוד שעה ({0})|בעוד שעתיים ({0})|בעוד {0} שעות\n\
לפני יום אחד ({0})|לפני יומיים ({0})|לפני {0} ימים\n\
בעוד יום ({0})|בעוד יומיים ({0})|בעוד {0} ימים\n\
לפני שבוע ({0})|לפני שבועיים ({0})|לפני {0} שבועות\n\
בעוד שבוע ({0})|בעוד שבועיים ({0})|בעוד {0} שבועות\n\
לפני חודש ({0})|לפני חודשיים ({0})|לפני {0} חודשים\n\
בעוד חודש ({0})|בעוד חודשיים ({0})|בעוד {0} חודשים\n\
לפני שנה|לפני שנתיים|לפני {0} שנים\n\
בעוד שנה|בעוד שנתיים|בעוד {0} שנים",
);

/// Hindi, `hi`.
pub static HI: Language = Language(
    "\
hi\n\
Deva\n\
IN\n\
0\n\
.\n\
,\n\
.|,\n\
-\n\
NaN\n\
2221\n\
0%\n\
¤0\n\
PHPPHP|THB฿|USD$\n\
one:i = 0 or n = 1\n\
जनवरी|फ़रवरी|मार्च|अप्रैल|मई|जून|जुलाई|अगस्त|सितंबर|अक्टूबर|नवंबर|दिसंबर\n\
\n\
जन॰|फ़र॰|मार्च|अप्रैल|मई|जून|जुल॰|अग॰|सित॰|अक्टू॰|नव॰|दिस॰\n\
\n\
सोमवार|मंगलवार|बुधवार|गुरुवार|शुक्रवार|शनिवार|रविवार\n\
\n\
सोम|मंगल|बुध|गुरु|शुक्र|शनि|रवि\n\
सो|मं|बु|गु|शु|श|र\n\
am|pm\n\
EEEE, d MMMM y\n\
d MMMM y\n\
d MMM y\n\
d/M/yy\n\
MMMM y\n\
h\n\
h:mm a\n\
HH:mm\n\
{1} को {0} बजे|{1} को {0} बजे|{1}, {0}|{1}, {0}\n\
कल|आज|कल\n\
अब\n\
पिछला माह|अगला माह\n\
पिछला वर्ष|अगला वर्ष\n\
{0} सेकंड पहले\n\
{0} सेकंड में\n\
{0} मिनट पहले\n\
{0} मिनट में\n\
{0} घंटे पहले\n\
{0} घंटे में\n\
{0} दिन पहले\n\
{0} दिन में\n\
{0} सप्ताह पहले\n\
{0} सप्ताह में\n\
{0} माह पहले\n\
{0} माह में\n\
{0} वर्ष पहले\n\
{0} वर्ष में",
);

/// Croatian, `hr`.
pub static HR: Language = Language(
    "\
hr\n\
Latn\n\
HR\n\
0\n\
,\n\
.\n\
,|.\n\
−\n\
NaN\n\
3331\n\
0\u{a0}%\n\
0\u{a0}¤\n\
AUDAUD|BRLBRL|CADCAD|CNYCNY|GBPGBP|HKDHKD|HRKkn|ILSILS|INRINR|JPYJPY|KRWKRW|MXNMXN|NZDNZD|PHPPHP|TWDTWD|USDUSD|VNDVND|XCDXCD|XPFXPF\n\
one:v = 0 and i % 10 = 1 and i % 100 != 11 or f % 10 = 1 and f % 100 != 11|few:v = 0 and i % 10 = 2..4 and i % 100 != 12..14 or f % 10 = 2..4 and f % 100 != 12..14\n\
siječnja|veljače|ožujka|travnja|svibnja|lipnja|srpnja|kolovoza|rujna|listopada|studenoga|prosinca\n\
siječanj|veljača|ožujak|travanj|svibanj|lipanj|srpanj|kolovoz|rujan|listopad|studeni|prosinac\n\
sij|velj|ožu|tra|svi|lip|srp|kol|ruj|lis|stu|pro\n\
\n\
ponedjeljak|utorak|srijeda|četvrtak|petak|subota|nedjelja\n\
\n\
pon|uto|sri|čet|pet|sub|ned\n\
pon|uto|sri|čet|pet|sub|ned\n\
AM|PM\n\
EEEE, d. MMMM y.\n\
d. MMMM y.\n\
d. MMM y.\n\
dd. MM. y.\n\
LLLL y.\n\
H\n\
hh:mm\u{202f}a\n\
HH:mm\n\
{1} 'u' {0}|{1} 'u' {0}|{1} {0}|{1} {0}\n\
jučer|danas|sutra\n\
sad\n\
prošli mjesec|sljedeći mjesec\n\
prošle godine|sljedeće godine\n\
prije {0} sekundu|prije {0} sekunde|prije {0} sekundi\n\
za {0} sekundu|za {0} sekunde|za {0} sekundi\n\
prije {0} minutu|prije {0} minute|prije {0} minuta\n\
za {0} minutu|za {0} minute|za {0} minuta\n\
prije {0} sat|prije {0} sata|prije {0} sati\n\
za {0} sat|za {0} sata|za {0} sati\n\
prije {0} dan|prije {0} dana|prije {0} dana\n\
za {0} dan|za {0} dana|za {0} dana\n\
prije {0} tjedan|prije {0} tjedna|prije {0} tjedana\n\
za {0} tjedan|za {0} tjedna|za {0} tjedana\n\
prije {0} mjesec|prije {0} mjeseca|prije {0} mjeseci\n\
za {0} mjesec|za {0} mjeseca|za {0} mjeseci\n\
prije {0} godinu|prije {0} godine|prije {0} godina\n\
za {0} godinu|za {0} godine|za {0} godina",
);

/// Hungarian, `hu`.
pub static HU: Language = Language(
    "\
hu\n\
Latn\n\
HU\n\
0\n\
,\n\
\u{a0}\n\
,|\u{a0}\n\
-\n\
NaN\n\
3332\n\
0%\n\
0\u{a0}¤\n\
AUDAUD|BRLBRL|CADCAD|CNYCNY|EUREUR|GBPGBP|HKDHKD|HUFFt|ILSILS|INRINR|JPY¥|KRWKRW|MXNMXN|NZDNZD|PHPPHP|TWDTWD|USDUSD|VNDVND|XCDXCD\n\
one:n = 1\n\
január|február|március|április|május|június|július|augusztus|szeptember|október|november|december\n\
\n\
jan.|febr.|márc.|ápr.|máj.|jún.|júl.|aug.|szept.|okt.|nov.|dec.\n\
\n\
hétfő|kedd|szerda|csütörtök|péntek|szombat|vasárnap\n\
\n\
H|K|Sze|Cs|P|Szo|V\n\
H|K|Sze|Cs|P|Szo|V\n\
de.|du.\n\
y. MMMM d., EEEE\n\
y. MMMM d.\n\
y. MMM d.\n\
y. MM. dd.\n\
y. MMMM\n\
H\n\
a\u{202f}h:mm\n\
H:mm\n\
{1} {0}|{1} {0}|{1} {0}|{1} {0}\n\
tegnap|ma|holnap\n\
most\n\
előző hónap|következő hónap\n\
előző év|következő év\n\
{0} másodperccel ezelőtt\n\
{0} másodperc múlva\n\
{0} perccel ezelőtt\n\
{0} perc múlva\n\
{0} órával ezelőtt\n\
{0} óra múlva\n\
{0} nappal ezelőtt\n\
{0} nap múlva\n\
{0} héttel ezelőtt\n\
{0} hét múlva\n\
{0} hónappal ezelőtt\n\
{0} hónap múlva\n\
{0} évvel ezelőtt\n\
{0} év múlva",
);

/// Armenian, `hy`.
pub static HY: Language = Language(
    "\
hy\n\
Armn\n\
AM\n\
0\n\
,\n\
\u{a0}\n\
,|\u{a0}\n\
-\n\
ՈչԹ\n\
3332\n\
0%\n\
0\u{a0}¤\n\
AMD֏|PHPPHP|THB฿|USD$\n\
one:i = 0,1\n\
հունվարի|փետրվարի|մարտի|ապրիլի|մայիսի|հունիսի|հուլիսի|օգոստոսի|սեպտեմբերի|հոկտեմբերի|նոյեմբերի|դեկտեմբերի\n\
հունվար|փետրվար|մարտ|ապրիլ|մայիս|հունիս|հուլիս|օգոստոս|սեպտեմբեր|հոկտեմբեր|նոյեմբեր|դեկտեմբեր\n\
հնվ|փտվ|մրտ|ապր|մյս|հնս|հլս|օգս|սեպ|հոկ|նոյ|դեկ\n\
\n\
երկուշաբթի|երեքշաբթի|չորեքշաբթի|հինգշաբթի|ուրբաթ|շաբաթ|կիրակի\n\
\n\
երկ|երք|չրք|հնգ|ուր|շբթ|կիր\n\
եկ|եք|չք|հգ|ու|շբ|կր\n\
AM|PM\n\
y թ. MMMM d, EEEE\n\
dd MMMM, y թ.\n\
dd MMM, y թ.\n\
dd.MM.yy\n\
y թ․ LLLL\n\
H\n\
h:mm a\n\
HH:mm\n\
{1}, {0}|{1}, {0}|{1}, {0}|{1}, {0}\n\
երեկ|այսօր|վաղը\n\
հիմա\n\
նախորդ ամիս|հաջորդ ամիս\n\
նախորդ տարի|հաջորդ տարի\n\
{0} վայրկյան առաջ\n\
{0} վայրկյանից\n\
{0} րոպե առաջ\n\
{0} րոպեից\n\
{0} ժամ առաջ\n\
{0} ժամից\n\
{0} օր առաջ\n\
{0} օրից\n\
{0} շաբաթ առաջ\n\
{0} շաբաթից\n\
{0} ամիս առաջ\n\
{0} ամսից\n\
{0} տարի առաջ\n\
{0} տարուց",
);

/// Indonesian, `id`.
pub static ID: Language = Language(
    "\
id\n\
Latn\n\
ID\n\
0\n\
,\n\
.\n\
,|.\n\
-\n\
NaN\n\
3331\n\
0%\n\
¤0\n\
AUDAU$|IDRRp|INRRs|PHPPHP|THB฿\n\
\n\
Januari|Februari|Maret|April|Mei|Juni|Juli|Agustus|September|Oktober|November|Desember\n\
\n\
Jan|Feb|Mar|Apr|Mei|Jun|Jul|Agu|Sep|Okt|Nov|Des\n\
\n\
Senin|Selasa|Rabu|Kamis|Jumat|Sabtu|Minggu\n\
\n\
Sen|Sel|Rab|Kam|Jum|Sab|Min\n\
Sen|Sel|Rab|Kam|Jum|Sab|Min\n\
AM|PM\n\
EEEE, dd MMMM y\n\
d MMMM y\n\
d MMM y\n\
dd/MM/yy\n\
MMMM y\n\
H\n\
h.mm\u{202f}a\n\
HH.mm\n\
{1} 'pukul' {0}|{1} 'pukul' {0}|{1}, {0}|{1}, {0}\n\
kemarin|hari ini|besok\n\
sekarang\n\
bulan lalu|bulan depan\n\
tahun lalu|tahun depan\n\
{0} detik yang lalu\n\
dalam {0} detik\n\
{0} menit yang lalu\n\
dalam {0} menit\n\
{0} jam yang lalu\n\
dalam {0} jam\n\
{0} hari yang lalu\n\
dalam {0} hari\n\
{0} minggu yang lalu\n\
dalam {0} minggu\n\
{0} bulan yang lalu\n\
dalam {0} bulan\n\
{0} tahun yang lalu\n\
dalam {0} tahun",
);

/// Icelandic, `is`.
pub static IS: Language = Language(
    "\
is\n\
Latn\n\
IS\n\
0\n\
,\n\
.\n\
,|.\n\
-\n\
NaN\n\
3331\n\
0%\n\
0\u{a0}¤\n\
AUDAUD|BRLBRL|CADCAD|EUREUR|GBPGBP|INRINR|ISKkr.|KRWKRW|MXNMXN|NZDNZD|PHPPHP|TWDTWD|USDUSD|VNDVND|XCGXCG\n\
one:t = 0 and i % 10 = 1 and i % 100 != 11 or t % 10 = 1 and t % 100 != 11\n\
janúar|febrúar|mars|apríl|maí|júní|júlí|ágúst|september|október|nóvember|desember\n\
\n\
jan.|feb.|mar.|apr.|maí|jún.|júl.|ágú.|sep.|okt.|nóv.|des.\n\
\n\
mánudagur|þriðjudagur|miðvikudagur|fimmtudagur|föstudagur|laugardagur|sunnudagur\n\
\n\
mán.|þri.|mið.|fim.|fös.|lau.|sun.\n\
má.|þr.|mi.|fi.|fö.|la.|su.\n\
f.h.|e.h.\n\
EEEE, d. MMMM y\n\
d. MMMM y\n\
d. MMM y\n\
d.M.y\n\
MMMM y\n\
H\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1} 'kl'. {0}|{1} 'kl'. {0}|{1}, {0}|{1}, {0}\n\
í gær|í dag|á morgun\n\
núna\n\
í síðasta mánuði|í næsta mánuði\n\
á síðasta ári|á næsta ári\n\
fyrir {0} sekúndu|fyrir {0} sekúndum\n\
eftir {0} sekúndu|eftir {0} sekúndur\n\
fyrir {0} mínútu|fyrir {0} mínútum\n\
eftir {0} mínútu|eftir {0} mínútur\n\
fyrir {0} klukkustund|fyrir {0} klukkustundum\n\
eftir {0} klukkustund|eftir {0} klukkustundir\n\
fyrir {0} degi|fyrir {0} dögum\n\
eftir {0} dag|eftir {0} daga\n\
fyrir {0} viku|fyrir {0} vikum\n\
eftir {0} viku|eftir {0} vikur\n\
fyrir {0} mánuði|fyrir {0} mánuðum\n\
eftir {0} mánuð|eftir {0} mánuði\n\
fyrir {0} ári|fyrir {0} árum\n\
eftir {0} ár",
);

/// Italian, `it`.
pub static IT: Language = Language(
    "\
it\n\
Latn\n\
IT\n\
0\n\
,\n\
.\n\
,|.\n\
-\n\
NaN\n\
3332\n\
0%\n\
0\u{a0}¤\n\
BRLBRL|HKDHKD|INRINR|JPYJPY|KRWKRW|MXNMXN|THB฿|TWDTWD|USDUSD|VNDVND|XCGCf\n\
one:i = 1 and v = 0|many:e = 0 and i != 0 and i % 1000000 = 0 and v = 0 or e != 0..5\n\
gennaio|febbraio|marzo|aprile|maggio|giugno|luglio|agosto|settembre|ottobre|novembre|dicembre\n\
\n\
gen|feb|mar|apr|mag|giu|lug|ago|set|ott|nov|dic\n\
\n\
lunedì|martedì|mercoledì|giovedì|venerdì|sabato|domenica\n\
\n\
lun|mar|mer|gio|ven|sab|dom\n\
lun|mar|mer|gio|ven|sab|dom\n\
AM|PM\n\
EEEE d MMMM y\n\
d MMMM y\n\
d MMM y\n\
dd/MM/yy\n\
MMMM y\n\
H\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1} 'alle' 'ore' {0}|{1} 'alle' 'ore' {0}|{1}, {0}|{1}, {0}\n\
ieri|oggi|domani\n\
ora\n\
mese scorso|mese prossimo\n\
anno scorso|anno prossimo\n\
{0} secondo fa|{0} secondi fa|{0} secondi fa\n\
tra {0} secondo|tra {0} secondi|tra {0} secondi\n\
{0} minuto fa|{0} minuti fa|{0} minuti fa\n\
tra {0} minuto|tra {0} minuti|tra {0} minuti\n\
{0} ora fa|{0} ore fa|{0} ore fa\n\
tra {0} ora|tra {0} ore|tra {0} ore\n\
{0} giorno fa|{0} giorni fa|{0} giorni fa\n\
tra {0} giorno|tra {0} giorni|tra {0} giorni\n\
{0} settimana fa|{0} settimane fa|{0} settimane fa\n\
tra {0} settimana|tra {0} settimane|tra {0} settimane\n\
{0} mese fa|{0} mesi fa|{0} mesi fa\n\
tra {0} mese|tra {0} mesi|tra {0} mesi\n\
{0} anno fa|{0} anni fa|{0} anni fa\n\
tra {0} anno|tra {0} anni|tra {0} anni",
);

/// Italian for Switzerland, `it-CH`.
pub static IT_CH: Language = Language(
    "\
it-CH\n\
Latn\n\
CH\n\
0\n\
.\n\
'\n\
.|'\n\
-\n\
NaN\n\
3332\n\
0%\n\
¤\u{a0}0;¤-0\n\
BRLBRL|HKDHKD|INRINR|JPYJPY|KRWKRW|MXNMXN|THB฿|TWDTWD|USDUSD|VNDVND|XCGCf\n\
one:i = 1 and v = 0|many:e = 0 and i != 0 and i % 1000000 = 0 and v = 0 or e != 0..5\n\
gennaio|febbraio|marzo|aprile|maggio|giugno|luglio|agosto|settembre|ottobre|novembre|dicembre\n\
\n\
gen|feb|mar|apr|mag|giu|lug|ago|set|ott|nov|dic\n\
\n\
lunedì|martedì|mercoledì|giovedì|venerdì|sabato|domenica\n\
\n\
lun|mar|mer|gio|ven|sab|dom\n\
lun|mar|mer|gio|ven|sab|dom\n\
AM|PM\n\
EEEE, d MMMM y\n\
d MMMM y\n\
d MMM y\n\
dd.MM.yy\n\
MMMM y\n\
H\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1} 'alle' 'ore' {0}|{1} 'alle' 'ore' {0}|{1}, {0}|{1}, {0}\n\
ieri|oggi|domani\n\
ora\n\
mese scorso|mese prossimo\n\
anno scorso|anno prossimo\n\
{0} secondo fa|{0} secondi fa|{0} secondi fa\n\
tra {0} secondo|tra {0} secondi|tra {0} secondi\n\
{0} minuto fa|{0} minuti fa|{0} minuti fa\n\
tra {0} minuto|tra {0} minuti|tra {0} minuti\n\
{0} ora fa|{0} ore fa|{0} ore fa\n\
tra {0} ora|tra {0} ore|tra {0} ore\n\
{0} giorno fa|{0} giorni fa|{0} giorni fa\n\
tra {0} giorno|tra {0} giorni|tra {0} giorni\n\
{0} settimana fa|{0} settimane fa|{0} settimane fa\n\
tra {0} settimana|tra {0} settimane|tra {0} settimane\n\
{0} mese fa|{0} mesi fa|{0} mesi fa\n\
tra {0} mese|tra {0} mesi|tra {0} mesi\n\
{0} anno fa|{0} anni fa|{0} anni fa\n\
tra {0} anno|tra {0} anni|tra {0} anni",
);

/// Japanese, `ja`.
pub static JA: Language = Language(
    "\
ja\n\
Jpan\n\
JP\n\
0\n\
.\n\
,\n\
.|,\n\
-\n\
NaN\n\
3331\n\
0%\n\
¤0\n\
CNY元|JPY￥|PHPPHP|USD$|XCGCg\n\
\n\
1月|2月|3月|4月|5月|6月|7月|8月|9月|10月|11月|12月\n\
\n\
1月|2月|3月|4月|5月|6月|7月|8月|9月|10月|11月|12月\n\
\n\
月曜日|火曜日|水曜日|木曜日|金曜日|土曜日|日曜日\n\
\n\
月|火|水|木|金|土|日\n\
月|火|水|木|金|土|日\n\
午前|午後\n\
y年M月d日EEEE\n\
y年M月d日\n\
y/MM/dd\n\
y/MM/dd\n\
y年M月\n\
H\n\
aK:mm\n\
H:mm\n\
{1} {0}|{1} {0}|{1} {0}|{1} {0}\n\
昨日|今日|明日\n\
今\n\
先月|来月\n\
昨年|来年\n\
{0} 秒前\n\
{0} 秒後\n\
{0} 分前\n\
{0} 分後\n\
{0} 時間前\n\
{0} 時間後\n\
{0} 日前\n\
{0} 日後\n\
{0} 週間前\n\
{0} 週間後\n\
{0} か月前\n\
{0} か月後\n\
{0} 年前\n\
{0} 年後",
);

/// Georgian, `ka`.
pub static KA: Language = Language(
    "\
ka\n\
Geor\n\
GE\n\
0\n\
,\n\
\u{a0}\n\
,|\u{a0}\n\
-\n\
არ\u{a0}არის\u{a0}რიცხვი\n\
3332\n\
0%\n\
0\u{a0}¤\n\
AUDAUD|CNYCNY|GEL₾|HKDHKD|ILSILS|INRINR|JPYJPY|KRWKRW|NZDNZD|PHPPHP|VNDVND\n\
one:n = 1\n\
იანვარი|თებერვალი|მარტი|აპრილი|მაისი|ივნისი|ივლისი|აგვისტო|სექტემბერი|ოქტომბერი|ნოემბერი|დეკემბერი\n\
\n\
იან|თებ|მარ|აპრ|მაი|ივნ|ივლ|აგვ|სექ|ოქტ|ნოე|დეკ\n\
\n\
ორშაბათი|სამშაბათი|ოთხშაბათი|ხუთშაბათი|პარასკევი|შაბათი|კვირა\n\
\n\
ორშ|სამ|ოთხ|ხუთ|პარ|შაბ|კვი\n\
ორ|სმ|ოთ|ხთ|პრ|შბ|კვ\n\
AM|PM\n\
EEEE, dd MMMM, y\n\
d MMMM, y\n\
d MMM. y\n\
dd.MM.yy\n\
MMMM, y\n\
H\n\
h:mm a\n\
HH:mm\n\
{1}, {0}|{1}, {0}|{1}, {0}|{1}, {0}\n\
გუშინ|დღეს|ხვალ\n\
ახლა\n\
გასულ თვეს|მომავალ თვეს\n\
გასულ წელს|მომავალ წელს\n\
{0} წამის წინ\n\
{0} წამში\n\
{0} წუთის წინ\n\
{0} წუთში\n\
{0} საათის წინ\n\
{0} საათში\n\
{0} დღის წინ\n\
{0} დღეში\n\
{0} კვირის წინ\n\
{0} კვირაში\n\
{0} თვის წინ\n\
{0} თვეში\n\
{0} წლის წინ\n\
{0} წელიწადში",
);

/// Kazakh, `kk`.
pub static KK: Language = Language(
    "\
kk\n\
Cyrl\n\
KZ\n\
0\n\
,\n\
\u{a0}\n\
,|\u{a0}\n\
-\n\
сан\u{a0}емес\n\
3331\n\
0%\n\
0\u{a0}¤\n\
KZT₸|LSLЛСЛ|PHPPHP|RUB₽|THB฿|USD$\n\
one:n = 1\n\
қаңтар|ақпан|наурыз|сәуір|мамыр|маусым|шілде|тамыз|қыркүйек|қазан|қараша|желтоқсан\n\
Қаңтар|Ақпан|Наурыз|Сәуір|Мамыр|Маусым|Шілде|Тамыз|Қыркүйек|Қазан|Қараша|Желтоқсан\n\
қаң.|ақп.|нау.|сәу.|мам.|мау.|шіл.|там.|қыр.|қаз.|қар.|жел.\n\
\n\
дүйсенбі|сейсенбі|сәрсенбі|бейсенбі|жұма|сенбі|жексенбі\n\
\n\
дс|сс|ср|бс|жм|сб|жс\n\
дс|сс|ср|бс|жм|сб|жс\n\
AM|PM\n\
y\u{202f}'ж'. d MMMM, EEEE\n\
y\u{202f}'ж'. d MMMM\n\
y\u{202f}'ж'. dd MMM\n\
dd.MM.yy\n\
y\u{202f}'ж'. MMMM\n\
H\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1}, {0}|{1}, {0}|{1}, {0}|{1}, {0}\n\
кеше|бүгін|ертең\n\
қазір\n\
өткен ай|келесі ай\n\
былтырғы жыл|келесі жыл\n\
{0} секунд бұрын\n\
{0} секундтан кейін\n\
{0} минут бұрын\n\
{0} минуттан кейін\n\
{0} сағат бұрын\n\
{0} сағаттан кейін\n\
{0} күн бұрын\n\
{0} күннен кейін\n\
{0} апта бұрын\n\
{0} аптадан кейін\n\
{0} ай бұрын\n\
{0} айдан кейін\n\
{0} жыл бұрын\n\
{0} жылдан кейін",
);

/// Khmer, `km`.
pub static KM: Language = Language(
    "\
km\n\
Khmr\n\
KH\n\
0\n\
.\n\
,\n\
.|,\n\
-\n\
NaN\n\
3331\n\
0%\n\
0¤\n\
KHR៛|LSLឡូទី|PHPPHP|THB฿|USD$\n\
\n\
មករា|កុម្ភៈ|មីនា|មេសា|ឧសភា|មិថុនា|កក្កដា|សីហា|កញ្ញា|តុលា|វិច្ឆិកា|ធ្នូ\n\
\n\
មករា|កុម្ភៈ|មីនា|មេសា|ឧសភា|មិថុនា|កក្កដា|សីហា|កញ្ញា|តុលា|វិច្ឆិកា|ធ្នូ\n\
\n\
ច័ន្ទ|អង្គារ|ពុធ|ព្រហស្បតិ៍|សុក្រ|សៅរ៍|អាទិត្យ\n\
ចន្ទ|អង្គារ|ពុធ|ព្រហស្បតិ៍|សុក្រ|សៅរ៍|អាទិត្យ\n\
ចន្ទ|អង្គារ|ពុធ|ព្រហ|សុក្រ|សៅរ៍|អាទិត្យ\n\
ច|អ|ពុ|ព្រ|សុ|ស|អា\n\
AM|PM\n\
EEEE d MMMM y\n\
d MMMM y\n\
d MMM y\n\
d/M/yy\n\
MMMM y\n\
h\n\
h:mm a\n\
HH:mm\n\
{1} នៅ\u{200b}ម៉ោង {0}|{1} នៅ\u{200b}ម៉ោង {0}|{1}, {0}|{1}, {0}\n\
ម្សិលមិញ|ថ្ងៃ\u{200b}នេះ|ថ្ងៃ\u{200b}ស្អែក\n\
ឥឡូវ\n\
ខែ\u{200b}មុន|ខែ\u{200b}ក្រោយ\n\
ឆ្នាំ\u{200b}មុន|ឆ្នាំ\u{200b}ក្រោយ\n\
{0} វិនាទី\u{200b}មុន\n\
{0} វិនាទីទៀត\n\
{0} នាទី\u{200b}មុន\n\
{0} នាទីទៀត\n\
{0} ម៉ោង\u{200b}មុន\n\
ក្នុង\u{200b}រយៈ\u{200b}ពេល {0} ម៉ោង\n\
{0} ថ្ងៃ\u{200b}មុន\n\
{0} ថ្ងៃទៀត\n\
{0} សប្ដាហ៍\u{200b}មុន\n\
{0} សប្ដាហ៍ទៀត\n\
{0} ខែមុន\n\
{0} ខែទៀត\n\
{0} ឆ្នាំ\u{200b}មុន\n\
{0} ឆ្នាំទៀត",
);

/// Kannada, `kn`.
pub static KN: Language = Language(
    "\
kn\n\
Knda\n\
IN\n\
0\n\
.\n\
,\n\
.|,\n\
-\n\
NaN\n\
3331\n\
0%\n\
¤0\n\
PHPPHP|THB฿|USD$\n\
one:i = 0 or n = 1\n\
ಜನವರಿ|ಫೆಬ್ರವರಿ|ಮಾರ್ಚ್|ಏಪ್ರಿಲ್|ಮೇ|ಜೂನ್|ಜುಲೈ|ಆಗಸ್ಟ್|ಸೆಪ್ಟೆಂಬರ್|ಅಕ್ಟೋಬರ್|ನವೆಂಬರ್|ಡಿಸೆಂಬರ್\n\
\n\
ಜನ|ಫೆಬ್ರ|ಮಾರ್ಚ್|ಏಪ್ರಿ|ಮೇ|ಜೂನ್|ಜುಲೈ|ಆಗ|ಸೆಪ್ಟೆಂ|ಅಕ್ಟೋ|ನವೆಂ|ಡಿಸೆಂ\n\
\n\
ಸೋಮವಾರ|ಮಂಗಳವಾರ|ಬುಧವಾರ|ಗುರುವಾರ|ಶುಕ್ರವಾರ|ಶನಿವಾರ|ಭಾನುವಾರ\n\
\n\
ಸೋಮ|ಮಂಗಳ|ಬುಧ|ಗುರು|ಶುಕ್ರ|ಶನಿ|ಭಾನು\n\
ಸೋಮ|ಮಂಗಳ|ಬುಧ|ಗುರು|ಶುಕ್ರ|ಶನಿ|ಭಾನು\n\
AM|PM\n\
EEEE, MMMM d, y\n\
MMMM d, y\n\
MMM d, y\n\
d/M/yy\n\
MMMM y\n\
h\n\
hh:mm a\n\
HH:mm\n\
{1} ರಂದು {0} ಸಮಯಕ್ಕೆ|{1} ರಂದು {0} ಸಮಯಕ್ಕೆ|{1}, {0}|{1}, {0}\n\
ನಿನ್ನೆ|ಇಂದು|ನಾಳೆ\n\
ಈಗ\n\
ಕಳೆದ ತಿಂಗಳು|ಮುಂದಿನ ತಿಂಗಳು\n\
ಹಿಂದಿನ ವರ್ಷ|ಮುಂದಿನ ವರ್ಷ\n\
{0} ಸೆಕೆಂಡ್ ಹಿಂದೆ|{0} ಸೆಕೆಂಡುಗಳ ಹಿಂದೆ\n\
{0} ಸೆಕೆಂಡ್\u{200c}ನಲ್ಲಿ|{0} ಸೆಕೆಂಡ್\u{200c}ಗಳಲ್ಲಿ\n\
{0} ನಿಮಿಷದ ಹಿಂದೆ|{0} ನಿಮಿಷಗಳ ಹಿಂದೆ\n\
{0} ನಿಮಿಷದಲ್ಲಿ|{0} ನಿಮಿಷಗಳಲ್ಲಿ\n\
{0} ಗಂಟೆ ಹಿಂದೆ|{0} ಗಂಟೆಗಳ ಹಿಂದೆ\n\
{0} ಗಂಟೆಯಲ್ಲಿ|{0} ಗಂಟೆಗಳಲ್ಲಿ\n\
{0} ದಿನದ ಹಿಂದೆ|{0} ದಿನಗಳ ಹಿಂದೆ\n\
{0} ದಿನದಲ್ಲಿ|{0} ದಿನಗಳಲ್ಲಿ\n\
{0} ವಾರದ ಹಿಂದೆ|{0} ವಾರಗಳ ಹಿಂದೆ\n\
{0} ವಾರದಲ್ಲಿ|{0} ವಾರಗಳಲ್ಲಿ\n\
{0} ತಿಂಗಳ ಹಿಂದೆ|{0} ತಿಂಗಳುಗಳ ಹಿಂದೆ\n\
{0} ತಿಂಗಳಲ್ಲಿ|{0} ತಿಂಗಳುಗಳಲ್ಲಿ\n\
{0} ವರ್ಷದ ಹಿಂದೆ|{0} ವರ್ಷಗಳ ಹಿಂದೆ\n\
{0} ವರ್ಷದಲ್ಲಿ|{0} ವರ್ಷಗಳಲ್ಲಿ",
);

/// Korean, `ko`.
pub static KO: Language = Language(
    "\
ko\n\
Kore\n\
KR\n\
0\n\
.\n\
,\n\
.|,\n\
-\n\
NaN\n\
3331\n\
0%\n\
¤0\n\
AUDAU$|PHPPHP\n\
\n\
1월|2월|3월|4월|5월|6월|7월|8월|9월|10월|11월|12월\n\
\n\
1월|2월|3월|4월|5월|6월|7월|8월|9월|10월|11월|12월\n\
\n\
월요일|화요일|수요일|목요일|금요일|토요일|일요일\n\
\n\
월|화|수|목|금|토|일\n\
월|화|수|목|금|토|일\n\
오전|오후\n\
y년 MMMM d일 EEEE\n\
y년 MMMM d일\n\
y. M. d.\n\
yy. M. d.\n\
y년 MMMM\n\
h\n\
a h:mm\n\
HH:mm\n\
{1} {0}|{1} {0}|{1} {0}|{1} {0}\n\
어제|오늘|내일\n\
지금\n\
지난달|다음 달\n\
작년|내년\n\
{0}초 전\n\
{0}초 후\n\
{0}분 전\n\
{0}분 후\n\
{0}시간 전\n\
{0}시간 후\n\
{0}일 전\n\
{0}일 후\n\
{0}주 전\n\
{0}주 후\n\
{0}개월 전\n\
{0}개월 후\n\
{0}년 전\n\
{0}년 후",
);

/// Kyrgyz, `ky`.
pub static KY: Language = Language(
    "\
ky\n\
Cyrl\n\
KG\n\
0\n\
,\n\
\u{a0}\n\
,|\u{a0}\n\
-\n\
сан\u{a0}эмес\n\
3331\n\
0%\n\
0\u{a0}¤\n\
AUDAUD|BRLBRL|CADCAD|GBPGBP|HKDHKD|ILSILS|INRINR|KGSсом|KRWKRW|MXNMXN|NZDNZD|PHPPHP|THB฿|TWDTWD|USDUSD|XCDXCD\n\
one:n = 1\n\
январь|февраль|март|апрель|май|июнь|июль|август|сентябрь|октябрь|ноябрь|декабрь\n\
Январь|Февраль|Март|Апрель|Май|Июнь|Июль|Август|Сентябрь|Октябрь|Ноябрь|Декабрь\n\
янв.|фев.|мар.|апр.|май|июн.|июл.|авг.|сен.|окт.|ноя.|дек.\n\
Янв|Фев|Мар|Апр|Май|Июн|Июл|Авг|Сен|Окт|Ноя|Дек\n\
дүйшөмбү|шейшемби|шаршемби|бейшемби|жума|ишемби|жекшемби\n\
\n\
дүй.|шейш.|шарш.|бейш.|жума|ишм.|жек.\n\
дш.|шш.|шр.|бш.|жм.|иш.|жш.\n\
тң|тк\n\
y-'ж'., d-MMMM, EEEE\n\
y-'ж'., d-MMMM\n\
y-'ж'., d-MMM\n\
d/M/yy\n\
y-'ж'., MMMM\n\
H\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1} {0}|{1} {0}|{1} {0}|{1} {0}\n\
кечээ|бүгүн|эртең\n\
азыр\n\
өткөн айда|эмдиги айда\n\
былтыр|эмдиги жылы\n\
{0} секунд мурун\n\
{0} секунддан кийин\n\
{0} мүнөт мурун\n\
{0} мүнөттөн кийин\n\
{0} саат мурун\n\
{0} сааттан кийин\n\
{0} күн мурун\n\
{0} күндөн кийин\n\
{0} апта мурун\n\
{0} аптадан кийин\n\
{0} ай мурун\n\
{0} айдан кийин\n\
{0} жыл мурун\n\
{0} жылдан кийин",
);

/// Lao, `lo`.
pub static LO: Language = Language(
    "\
lo\n\
Laoo\n\
LA\n\
0\n\
,\n\
.\n\
,|.\n\
-\n\
ບໍ່\u{200b}ແມ່ນ\u{200b}ໂຕ\u{200b}ເລກ\n\
3331\n\
0%\n\
¤0;¤-0\n\
LAK₭|PHPPHP|THB฿\n\
\n\
ມັງກອນ|ກຸມພາ|ມີນາ|ເມສາ|ພຶດສະພາ|ມິຖຸນາ|ກໍລະກົດ|ສິງຫາ|ກັນຍາ|ຕຸລາ|ພະຈິກ|ທັນວາ\n\
\n\
ມ.ກ.|ກ.ພ.|ມ.ນ.|ມ.ສ.|ພ.ພ.|ມິ.ຖ.|ກ.ລ.|ສ.ຫ.|ກ.ຍ.|ຕ.ລ.|ພ.ຈ.|ທ.ວ.\n\
\n\
ວັນຈັນ|ວັນອັງຄານ|ວັນພຸດ|ວັນພະຫັດ|ວັນສຸກ|ວັນເສົາ|ວັນອາທິດ\n\
\n\
ຈັນ|ອັງຄານ|ພຸດ|ພະຫັດ|ສຸກ|ເສົາ|ອາທິດ\n\
ຈ.|ອ.|ພ.|ພຫ.|ສຸ.|ສ.|ອາ.\n\
ກ່ອນທ່ຽງ|ຫຼັງທ່ຽງ\n\
EEEE, d MMMM y\n\
d MMMM y\n\
d MMM y\n\
d/M/y\n\
MMMM y\n\
H\n\
h:mm a\n\
H:mm\n\
{1}, {0}|{1}, {0}|{1}, {0}|{1}, {0}\n\
ມື້ວານ|ມື້ນີ້|ມື້ອື່ນ\n\
ຕອນນີ້\n\
ເດືອນແລ້ວ|ເດືອນໜ້າ\n\
ປີກາຍ|ປີໜ້າ\n\
{0} ວິນາທີກ່ອນ\n\
ໃນອີກ {0} ວິນາທີ\n\
{0} ນາທີກ່ອນ\n\
ໃນອີກ {0} ນາທີ\n\
{0} ຊົ່ວໂມງກ່ອນ\n\
ໃນອີກ {0} ຊົ່ວໂມງ\n\
{0} ມື້ກ່ອນ\n\
ໃນອີກ {0} ມື້\n\
{0} ອາທິດກ່ອນ\n\
ໃນອີກ {0} ອາທິດ\n\
{0} ເດືອນກ່ອນ\n\
ໃນອີກ {0} ເດືອນ\n\
{0} ປີກ່ອນ\n\
ໃນອີກ {0} ປີ",
);

/// Lithuanian, `lt`.
pub static LT: Language = Language(
    "\
lt\n\
Latn\n\
LT\n\
0\n\
,\n\
\u{a0}\n\
,|\u{a0}\n\
−\n\
NaN\n\
3331\n\
0\u{a0}%\n\
0\u{a0}¤\n\
AUDAUD|BRLBRL|CADCAD|CNYCNY|GBPGBP|HKDHKD|ILSILS|INRINR|JPYJPY|KRWKRW|MXNMXN|NZDNZD|PHPPHP|TWDTWD|USDUSD|VNDVND|XAFXAF|XCDXCD|XOFXOF|XPFXPF\n\
one:n % 10 = 1 and n % 100 != 11..19|few:n % 10 = 2..9 and n % 100 != 11..19|many:f != 0\n\
sausio|vasario|kovo|balandžio|gegužės|birželio|liepos|rugpjūčio|rugsėjo|spalio|lapkričio|gruodžio\n\
sausis|vasaris|kovas|balandis|gegužė|birželis|liepa|rugpjūtis|rugsėjis|spalis|lapkritis|gruodis\n\
saus.|vas.|kov.|bal.|geg.|birž.|liep.|rugp.|rugs.|spal.|lapkr.|gruod.\n\
\n\
pirmadienis|antradienis|trečiadienis|ketvirtadienis|penktadienis|šeštadienis|sekmadienis\n\
\n\
pr|an|tr|kt|pn|št|sk\n\
Pr|An|Tr|Kt|Pn|Št|Sk\n\
priešpiet|popiet\n\
y 'm'. MMMM d 'd'., EEEE\n\
y 'm'. MMMM d 'd'.\n\
y-MM-dd\n\
y-MM-dd\n\
y 'm'. LLLL\n\
H\n\
hh:mm\u{202f}a\n\
HH:mm\n\
{1} {0}|{1} {0}|{1} {0}|{1} {0}\n\
vakar|šiandien|rytoj\n\
dabar\n\
praėjusį mėnesį|kitą mėnesį\n\
praėjusiais metais|kitais metais\n\
prieš {0} sekundę|prieš {0} sekundes|prieš {0} sekundės|prieš {0} sekundžių\n\
po {0} sekundės|po {0} sekundžių|po {0} sekundės|po {0} sekundžių\n\
prieš {0} minutę|prieš {0} minutes|prieš {0} minutės|prieš {0} minučių\n\
po {0} minutės|po {0} minučių|po {0} minutės|po {0} minučių\n\
prieš {0} valandą|prieš {0} valandas|prieš {0} valandos|prieš {0} valandų\n\
po {0} valandos|po {0} valandų|po {0} valandos|po {0} valandų\n\
prieš {0} dieną|prieš {0} dienas|prieš {0} dienos|prieš {0} dienų\n\
po {0} dienos|po {0} dienų|po {0} dienos|po {0} dienų\n\
prieš {0} savaitę|prieš {0} savaites|prieš {0} savaitės|prieš {0} savaičių\n\
po {0} savaitės|po {0} savaičių|po {0} savaitės|po {0} savaičių\n\
prieš {0} mėnesį|prieš {0} mėnesius|prieš {0} mėnesio|prieš {0} mėnesių\n\
po {0} mėnesio|po {0} mėnesių|po {0} mėnesio|po {0} mėnesių\n\
prieš {0} metus|prieš {0} metus|prieš {0} metų|prieš {0} metų\n\
po {0} metų",
);

/// Latvian, `lv`.
pub static LV: Language = Language(
    "\
lv\n\
Latn\n\
LV\n\
0\n\
,\n\
\u{a0}\n\
,|\u{a0}\n\
-\n\
NS\n\
3332\n\
0%\n\
0\u{a0}¤\n\
AUDAU$|JPY¥|LVLLs|PHPPHP|THB฿|USD$\n\
zero:n % 10 = 0 or n % 100 = 11..19 or v = 2 and f % 100 = 11..19|one:n % 10 = 1 and n % 100 != 11 or v = 2 and f % 10 = 1 and f % 100 != 11 or v != 2 and f % 10 = 1\n\
janvāris|februāris|marts|aprīlis|maijs|jūnijs|jūlijs|augusts|septembris|oktobris|novembris|decembris\n\
\n\
janv.|febr.|marts|apr.|maijs|jūn.|jūl.|aug.|sept.|okt.|nov.|dec.\n\
\n\
pirmdiena|otrdiena|trešdiena|ceturtdiena|piektdiena|sestdiena|svētdiena\n\
Pirmdiena|Otrdiena|Trešdiena|Ceturtdiena|Piektdiena|Sestdiena|Svētdiena\n\
pirmd.|otrd.|trešd.|ceturtd.|piektd.|sestd.|svētd.\n\
Pr|Ot|Tr|Ce|Pk|Se|Sv\n\
priekšp.|pēcp.\n\
EEEE, y. 'gada' d. MMMM\n\
y. 'gada' d. MMMM\n\
y. 'gada' d. MMM\n\
dd.MM.yy\n\
y. 'g'. MMMM\n\
H\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1} {0}|{1} {0}|{1} {0}|{1} {0}\n\
vakar|šodien|rīt\n\
tagad\n\
pagājušajā mēnesī|nākamajā mēnesī\n\
pagājušajā gadā|nākamajā gadā\n\
pirms {0} sekundēm|pirms {0} sekundes|pirms {0} sekundēm\n\
pēc {0} sekundēm|pēc {0} sekundes|pēc {0} sekundēm\n\
pirms {0} minūtēm|pirms {0} minūtes|pirms {0} minūtēm\n\
pēc {0} minūtēm|pēc {0} minūtes|pēc {0} minūtēm\n\
pirms {0} stundām|pirms {0} stundas|pirms {0} stundām\n\
pēc {0} stundām|pēc {0} stundas|pēc {0} stundām\n\
pirms {0} dienām|pirms {0} dienas|pirms {0} dienām\n\
pēc {0} dienām|pēc {0} dienas|pēc {0} dienām\n\
pirms {0} nedēļām|pirms {0} nedēļas|pirms {0} nedēļām\n\
pēc {0} nedēļām|pēc {0} nedēļas|pēc {0} nedēļām\n\
pirms {0} mēnešiem|pirms {0} mēneša|pirms {0} mēnešiem\n\
pēc {0} mēnešiem|pēc {0} mēneša|pēc {0} mēnešiem\n\
pirms {0} gadiem|pirms {0} gada|pirms {0} gadiem\n\
pēc {0} gadiem|pēc {0} gada|pēc {0} gadiem",
);

/// Macedonian, `mk`.
pub static MK: Language = Language(
    "\
mk\n\
Cyrl\n\
MK\n\
0\n\
,\n\
.\n\
,|.\n\
-\n\
NaN\n\
3331\n\
0\u{a0}%\n\
0\u{a0}¤\n\
AUDAUD|CNYCNY|GBPGBP|HKDHKD|ILSILS|INRINR|JPYJPY|KRWKRW|MKDден.|NZDNZD|PHPPHP|TWDTWD|VNDVND\n\
one:v = 0 and i % 10 = 1 and i % 100 != 11 or f % 10 = 1 and f % 100 != 11\n\
јануари|февруари|март|април|мај|јуни|јули|август|септември|октомври|ноември|декември\n\
\n\
јан.|фев.|мар.|апр.|мај|јун.|јул.|авг.|сеп.|окт.|ное.|дек.\n\
\n\
понеделник|вторник|среда|четврток|петок|сабота|недела\n\
\n\
пон.|вто.|сре.|чет.|пет.|саб.|нед.\n\
пон.|вто.|сре.|чет.|пет.|саб.|нед.\n\
претпл.|попл.\n\
EEEE, d MMMM y\u{202f}'г'.\n\
d MMMM y\u{202f}'г'.\n\
d MMM y\u{202f}'г'.\n\
d.M.y\u{202f}'г'.\n\
MMMM y\u{202f}'г'.\n\
H\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1}, 'во' {0}|{1}, 'во' {0}|{1}, 'во' {0}|{1}, {0}\n\
вчера|денес|утре\n\
сега\n\
минатиот месец|следниот месец\n\
лани|догодина\n\
пред {0} секунда|пред {0} секунди\n\
за {0} секунда|за {0} секунди\n\
пред {0} минута|пред {0} минути\n\
за {0} минута|за {0} минути\n\
пред {0} час|пред {0} часа\n\
за {0} час|за {0} часа\n\
пред {0} ден|пред {0} дена\n\
за {0} ден|за {0} дена\n\
пред {0} седмица|пред {0} седмици\n\
за {0} седмица|за {0} седмици\n\
пред {0} месец|пред {0} месеци\n\
за {0} месец|за {0} месеци\n\
пред {0} година|пред {0} години\n\
за {0} година|за {0} години",
);

/// Malayalam, `ml`.
pub static ML: Language = Language(
    "\
ml\n\
Mlym\n\
IN\n\
0\n\
.\n\
,\n\
.|,\n\
-\n\
NaN\n\
2331\n\
0%\n\
¤0\n\
JPY¥|PHPPHP|THB฿|USD$\n\
one:n = 1\n\
ജനുവരി|ഫെബ്രുവരി|മാർച്ച്|ഏപ്രിൽ|മേയ്|ജൂൺ|ജൂലൈ|ഓഗസ്റ്റ്|സെപ്റ്റംബർ|ഒക്\u{200c}ടോബർ|നവംബർ|ഡിസംബർ\n\
\n\
ജനു|ഫെബ്രു|മാർ|ഏപ്രി|മേയ്|ജൂൺ|ജൂലൈ|ഓഗ|സെപ്റ്റം|ഒക്ടോ|നവം|ഡിസം\n\
\n\
തിങ്കളാഴ്\u{200c}ച|ചൊവ്വാഴ്ച|ബുധനാഴ്\u{200c}ച|വ്യാഴാഴ്\u{200c}ച|വെള്ളിയാഴ്\u{200c}ച|ശനിയാഴ്\u{200c}ച|ഞായറാഴ്\u{200c}ച\n\
തിങ്കളാഴ്\u{200c}ച|ചൊവ്വാഴ്\u{200c}ച|ബുധനാഴ്\u{200c}ച|വ്യാഴാഴ്\u{200c}ച|വെള്ളിയാഴ്\u{200c}ച|ശനിയാഴ്\u{200c}ച|ഞായറാഴ്\u{200c}ച\n\
തിങ്കൾ|ചൊവ്വ|ബുധൻ|വ്യാഴം|വെള്ളി|ശനി|ഞായർ\n\
തി|ചൊ|ബു|വ്യാ|വെ|ശ|ഞാ\n\
AM|PM\n\
y MMMM d, EEEE\n\
y MMMM d\n\
y MMM d\n\
d/M/yy\n\
y MMMM\n\
h\n\
h:mm a\n\
HH:mm\n\
{1}, {0}-ന്|{1}, {0}-ന്|{1}, {0}|{1}, {0}\n\
ഇന്നലെ|ഇന്ന്|നാളെ\n\
ഇപ്പോൾ\n\
കഴിഞ്ഞ മാസം|അടുത്ത മാസം\n\
കഴിഞ്ഞ വർഷം|അടുത്തവർഷം\n\
{0} സെക്കൻഡ് മുമ്പ്\n\
{0} സെക്കൻഡിൽ\n\
{0} മിനിറ്റ് മുമ്പ്\n\
{0} മിനിറ്റിൽ\n\
{0} മണിക്കൂർ മുമ്പ്\n\
{0} മണിക്കൂറിൽ\n\
{0} ദിവസം മുമ്പ്\n\
{0} ദിവസത്തിൽ\n\
{0} ആഴ്ച മുമ്പ്\n\
{0} ആഴ്ചയിൽ\n\
{0} മാസം മുമ്പ്\n\
{0} മാസത്തിൽ\n\
{0} വർഷം മുമ്പ്\n\
{0} വർഷത്തിൽ",
);

/// Mongolian, `mn`.
pub static MN: Language = Language(
    "\
mn\n\
Cyrl\n\
MN\n\
0\n\
.\n\
,\n\
.|,\n\
-\n\
NaN\n\
3331\n\
0%\n\
¤\u{a0}0\n\
MNT₮|PHPPHP|THB฿|USD$\n\
one:n = 1\n\
нэгдүгээр сар|хоёрдугаар сар|гуравдугаар сар|дөрөвдүгээр сар|тавдугаар сар|зургаадугаар сар|долоодугаар сар|наймдугаар сар|есдүгээр сар|аравдугаар сар|арван нэгдүгээр сар|арван хоёрдугаар сар\n\
Нэгдүгээр сар|Хоёрдугаар сар|Гуравдугаар сар|Дөрөвдүгээр сар|Тавдугаар сар|Зургаадугаар сар|Долоодугаар сар|Наймдугаар сар|Есдүгээр сар|Аравдугаар сар|Арван нэгдүгээр сар|Арван хоёрдугаар сар\n\
1-р сар|2-р сар|3-р сар|4-р сар|5-р сар|6-р сар|7-р сар|8-р сар|9-р сар|10-р сар|11-р сар|12-р сар\n\
\n\
даваа|мягмар|лхагва|пүрэв|баасан|бямба|ням\n\
Даваа|Мягмар|Лхагва|Пүрэв|Баасан|Бямба|Ням\n\
Да|Мя|Лх|Пү|Ба|Бя|Ня\n\
Да|Мя|Лх|Пү|Ба|Бя|Ня\n\
ү.ө.|ү.х.\n\
y\u{202f}'оны' MMMM'ын' d, EEEE 'гараг'\n\
y\u{202f}'оны' MMMM'ын' d\n\
y\u{202f}'оны' MMM'ын' d\n\
y.MM.dd\n\
y\u{202f}'оны' MMMM\n\
H\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1} {0}|{1} {0}|{1} {0}|{1} {0}\n\
өчигдөр|өнөөдөр|маргааш\n\
одоо\n\
өнгөрсөн сар|ирэх сар\n\
өнгөрсөн жил|ирэх жил\n\
{0} секундын өмнө\n\
{0} секундын дараа\n\
{0} минутын өмнө\n\
{0} минутын дараа\n\
{0} цагийн өмнө\n\
{0} цагийн дараа\n\
{0} өдрийн өмнө\n\
{0} өдрийн дараа\n\
{0} долоо хоногийн өмнө\n\
{0} долоо хоногийн дараа\n\
{0} сарын өмнө\n\
{0} сарын дараа\n\
{0} жилийн өмнө\n\
{0} жилийн дараа",
);

/// Marathi, `mr`.
pub static MR: Language = Language(
    "\
mr\n\
Deva\n\
IN\n\
०\n\
.\n\
,\n\
.|,\n\
-\n\
NaN\n\
2331\n\
0%\n\
¤0\n\
PHPPHP|THB฿|USD$\n\
one:n = 1\n\
जानेवारी|फेब्रुवारी|मार्च|एप्रिल|मे|जून|जुलै|ऑगस्ट|सप्टेंबर|ऑक्टोबर|नोव्हेंबर|डिसेंबर\n\
\n\
जाने|फेब्रु|मार्च|एप्रि|मे|जून|जुलै|ऑग|सप्टें|ऑक्टो|नोव्हें|डिसें\n\
\n\
सोमवार|मंगळवार|बुधवार|गुरुवार|शुक्रवार|शनिवार|रविवार\n\
\n\
सोम|मंगळ|बुध|गुरु|शुक्र|शनि|रवि\n\
सो|मं|बु|गु|शु|श|र\n\
AM|PM\n\
EEEE, d MMMM, y\n\
d MMMM, y\n\
d MMM, y\n\
d/M/yy\n\
MMMM y\n\
h\n\
h:mm a\n\
H:mm\n\
{1} रोजी {0}|{1} रोजी {0} वाजता|{1}, {0}|{1}, {0}\n\
काल|आज|उद्या\n\
आत्ता\n\
मागील महिना|पुढील महिना\n\
मागील वर्ष|पुढील वर्ष\n\
{0} सेकंदापूर्वी|{0} सेकंदांपूर्वी\n\
{0} सेकंदामध्ये|{0} सेकंदांमध्ये\n\
{0} मिनिटापूर्वी|{0} मिनिटांपूर्वी\n\
{0} मिनिटामध्ये|{0} मिनिटांमध्ये\n\
{0} तासापूर्वी|{0} तासांपूर्वी\n\
{0} तासामध्ये|{0} तासांमध्ये\n\
{0} दिवसापूर्वी|{0} दिवसांपूर्वी\n\
येत्या {0} दिवसामध्ये|येत्या {0} दिवसांमध्ये\n\
{0} आठवड्यापूर्वी|{0} आठवड्यांपूर्वी\n\
{0} आठवड्यामध्ये|{0} आठवड्यांमध्ये\n\
{0} महिन्यापूर्वी|{0} महिन्यांपूर्वी\n\
येत्या {0} महिन्यामध्ये|येत्या {0} महिन्यांमध्ये\n\
{0} वर्षापूर्वी|{0} वर्षांपूर्वी\n\
येत्या {0} वर्षामध्ये|येत्या {0} वर्षांमध्ये",
);

/// Malay, `ms`.
pub static MS: Language = Language(
    "\
ms\n\
Latn\n\
MY\n\
0\n\
.\n\
,\n\
.|,\n\
-\n\
NaN\n\
3331\n\
0%\n\
¤0\n\
CADCAD|MXNMXN|MYRRM|PHPPHP|USDUSD\n\
\n\
Januari|Februari|Mac|April|Mei|Jun|Julai|Ogos|September|Oktober|November|Disember\n\
\n\
Jan|Feb|Mac|Apr|Mei|Jun|Jul|Ogo|Sep|Okt|Nov|Dis\n\
\n\
Isnin|Selasa|Rabu|Khamis|Jumaat|Sabtu|Ahad\n\
\n\
Isn|Sel|Rab|Kha|Jum|Sab|Ahd\n\
Is|Se|Ra|Kh|Ju|Sa|Ah\n\
PG|PTG\n\
EEEE, d MMMM y\n\
d MMMM y\n\
d MMM y\n\
d/MM/yy\n\
MMMM y\n\
h\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1} 'pada' {0}|{1} 'pada' {0}|{1}, {0}|{1}, {0}\n\
semalam|hari ini|esok\n\
sekarang\n\
bulan lalu|bulan depan\n\
tahun lalu|tahun depan\n\
{0} saat lalu\n\
dalam {0} saat\n\
{0} minit lalu\n\
dalam {0} minit\n\
{0} jam lalu\n\
dalam {0} jam\n\
{0} hari lalu\n\
dalam {0} hari\n\
{0} minggu lalu\n\
dalam {0} minggu\n\
{0} bulan lalu\n\
dalam {0} bulan\n\
{0} tahun lalu\n\
dalam {0} tahun",
);

/// Burmese, `my`.
pub static MY: Language = Language(
    "\
my\n\
Mymr\n\
MM\n\
၀\n\
.\n\
,\n\
.|,\n\
-\n\
ဂဏန်းမဟုတ်သော\n\
3331\n\
0%\n\
0\u{a0}¤\n\
ANGNAf|AWGAfl|HTGG|MMKK|PABB/.|THB฿|TTDTT$\n\
\n\
ဇန်နဝါရီ|ဖေဖော်ဝါရီ|မတ်|ဧပြီ|မေ|ဇွန်|ဇူလိုင်|ဩဂုတ်|စက်တင်ဘာ|အောက်တိုဘာ|နိုဝင်ဘာ|ဒီဇင်ဘာ\n\
\n\
ဇန်|ဖေ|မတ်|ဧ|မေ|ဇွန်|ဇူ|ဩ|စက်|အောက်|နို|ဒီ\n\
\n\
တနင်္လာ|အင်္ဂါ|ဗုဒ္ဓဟူး|ကြာသပတေး|သောကြာ|စနေ|တနင်္ဂနွေ\n\
\n\
တနင်္လာ|အင်္ဂါ|ဗုဒ္ဓဟူး|ကြာသပတေး|သောကြာ|စနေ|တနင်္ဂနွေ\n\
လာ|ဂါ|ဟူး|တေး|ကြာ|နေ|နွေ\n\
နံနက်|ညနေ\n\
y MMMM d EEEE\n\
y MMMM d\n\
y MMM d\n\
d/M/yy\n\
y MMMM\n\
H\n\
a h:mm\n\
H:mm\n\
{1} {0}|{1} {0}|{1} {0}|{1} {0}\n\
မနေ့က|ယနေ့|မနက်ဖြန်\n\
ယခု\n\
ပြီးခဲ့သည့်လ|လာမည့်လ\n\
ယမန်နှစ်|လာမည့်နှစ်\n\
ပြီးခဲ့သည့် {0} စက္ကန့်\n\
{0} စက္ကန့်အတွင်း\n\
ပြီးခဲ့သည့် {0} မိနစ်\n\
{0} မိနစ်အတွင်း\n\
ပြီးခဲ့သည့် {0} နာရီ\n\
{0} နာရီအတွင်း\n\
ပြီးခဲ့သည့် {0} ရက်\n\
{0} ရက်အတွင်း\n\
ပြီးခဲ့သည့် {0} ပတ်\n\
{0} ပတ်အတွင်း\n\
ပြီးခဲ့သည့် {0} လ\n\
{0} လအတွင်း\n\
ပြီးခဲ့သည့် {0} နှစ်\n\
{0} နှစ်အတွင်း",
);

/// Norwegian Bokmål, `nb`.
pub static NB: Language = Language(
    "\
nb\n\
Latn\n\
NO\n\
0\n\
,\n\
\u{a0}\n\
,|\u{a0}\n\
−\n\
NaN\n\
3331\n\
0\u{a0}%\n\
0\u{a0}¤;-0\u{a0}¤\n\
AUDAUD|BRLBRL|CADCAD|CNYCNY|HKDHKD|ILSILS|INRINR|JPYJPY|KRWKRW|MXNMXN|NOKkr|NZDNZD|PHPPHP|TWDTWD|USDUSD|VNDVND|XAFXAF|XCDXCD|XPFXPF\n\
one:n = 1\n\
januar|februar|mars|april|mai|juni|juli|august|september|oktober|november|desember\n\
\n\
jan.|feb.|mars|apr.|mai|juni|juli|aug.|sep.|okt.|nov.|des.\n\
jan|feb|mar|apr|mai|jun|jul|aug|sep|okt|nov|des\n\
mandag|tirsdag|onsdag|torsdag|fredag|lørdag|søndag\n\
\n\
man.|tir.|ons.|tor.|fre.|lør.|søn.\n\
ma.|ti.|on.|to.|fr.|lø.|sø.\n\
a.m.|p.m.\n\
EEEE d. MMMM y\n\
d. MMMM y\n\
d. MMM y\n\
dd.MM.y\n\
MMMM y\n\
H\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1} 'kl'. {0}|{1} 'kl'. {0}|{1}, {0}|{1}, {0}\n\
i går|i dag|i morgen\n\
nå\n\
forrige måned|neste måned\n\
i fjor|neste år\n\
for {0} sekund siden|for {0} sekunder siden\n\
om {0} sekund|om {0} sekunder\n\
for {0} minutt siden|for {0} minutter siden\n\
om {0} minutt|om {0} minutter\n\
for {0} time siden|for {0} timer siden\n\
om {0} time|om {0} timer\n\
for {0} døgn siden\n\
om {0} døgn\n\
for {0} uke siden|for {0} uker siden\n\
om {0} uke|om {0} uker\n\
for {0} måned siden|for {0} måneder siden\n\
om {0} måned|om {0} måneder\n\
for {0} år siden\n\
om {0} år",
);

/// Nepali, `ne`.
pub static NE: Language = Language(
    "\
ne\n\
Deva\n\
NP\n\
०\n\
.\n\
,\n\
.|,\n\
-\n\
NaN\n\
2221\n\
0%\n\
¤\u{a0}0\n\
NPRनेरू|PHPPHP|THB฿\n\
one:n = 1\n\
जनवरी|फेब्रुअरी|मार्च|अप्रिल|मे|जुन|जुलाई|अगस्ट|सेप्टेम्बर|अक्टोबर|नोभेम्बर|डिसेम्बर\n\
\n\
जनवरी|फेब्रुअरी|मार्च|अप्रिल|मे|जुन|जुलाई|अगस्ट|सेप्टेम्बर|अक्टोबर|नोभेम्बर|डिसेम्बर\n\
\n\
सोमबार|मङ्गलबार|बुधबार|बिहिबार|शुक्रबार|शनिबार|आइतबार\n\
\n\
सोम|मङ्गल|बुध|बिहि|शुक्र|शनि|आइत\n\
सोम|मङ्गल|बुध|बिहि|शुक्र|शनि|आइत\n\
पूर्वाह्न|अपराह्न\n\
y MMMM d, EEEE\n\
y MMMM d\n\
y MMM d\n\
yy/M/d\n\
y MMMM\n\
H\n\
h:mm a\n\
HH:mm\n\
{1}: {0}|{1}: {0}|{1}, {0}|{1}, {0}\n\
हिजो|आज|भोलि\n\
अहिले\n\
गत महिना|अर्को महिना\n\
गत वर्ष|आगामी वर्ष\n\
{0} सेकेन्ड पहिले\n\
{0} सेकेन्डमा\n\
{0} मिनेट पहिले\n\
{0} मिनेटमा\n\
{0} घण्टा पहिले\n\
{0} घण्टामा\n\
{0} दिन पहिले\n\
{0} दिनमा\n\
{0} हप्ता पहिले\n\
{0} हप्तामा\n\
{0} महिना पहिले\n\
{0} महिनामा\n\
{0} वर्ष अघि\n\
{0} वर्षमा",
);

/// Dutch, `nl`.
pub static NL: Language = Language(
    "\
nl\n\
Latn\n\
NL\n\
0\n\
,\n\
.\n\
,|.\n\
-\n\
NaN\n\
3331\n\
0%\n\
¤\u{a0}0;¤\u{a0}-0\n\
AUDAU$|CADC$|FJDFJ$|PHPPHP|SBDSI$|THB฿|XPFXPF|ZWGZiG\n\
one:i = 1 and v = 0\n\
januari|februari|maart|april|mei|juni|juli|augustus|september|oktober|november|december\n\
\n\
jan|feb|mrt|apr|mei|jun|jul|aug|sep|okt|nov|dec\n\
\n\
maandag|dinsdag|woensdag|donderdag|vrijdag|zaterdag|zondag\n\
\n\
ma|di|wo|do|vr|za|zo\n\
ma|di|wo|do|vr|za|zo\n\
a.m.|p.m.\n\
EEEE d MMMM y\n\
d MMMM y\n\
d MMM y\n\
dd-MM-y\n\
MMMM y\n\
H\n\
h:mm a\n\
HH:mm\n\
{1} 'om' {0}|{1} 'om' {0}|{1}, {0}|{1}, {0}\n\
gisteren|vandaag|morgen\n\
nu\n\
vorige maand|volgende maand\n\
vorig jaar|volgend jaar\n\
{0} seconde geleden|{0} seconden geleden\n\
over {0} seconde|over {0} seconden\n\
{0} minuut geleden|{0} minuten geleden\n\
over {0} minuut|over {0} minuten\n\
{0} uur geleden\n\
over {0} uur\n\
{0} dag geleden|{0} dagen geleden\n\
over {0} dag|over {0} dagen\n\
{0} week geleden|{0} weken geleden\n\
over {0} week|over {0} weken\n\
{0} maand geleden|{0} maanden geleden\n\
over {0} maand|over {0} maanden\n\
{0} jaar geleden\n\
over {0} jaar",
);

/// Flemish, `nl-BE`.
pub static NL_BE: Language = Language(
    "\
nl-BE\n\
Latn\n\
BE\n\
0\n\
,\n\
.\n\
,|.\n\
-\n\
NaN\n\
3331\n\
0%\n\
¤\u{a0}0;¤\u{a0}-0\n\
AUDAU$|CADC$|FJDFJ$|PHPPHP|SBDSI$|THB฿|XPFXPF|ZWGZiG\n\
one:i = 1 and v = 0\n\
januari|februari|maart|april|mei|juni|juli|augustus|september|oktober|november|december\n\
\n\
jan|feb|mrt|apr|mei|jun|jul|aug|sep|okt|nov|dec\n\
\n\
maandag|dinsdag|woensdag|donderdag|vrijdag|zaterdag|zondag\n\
\n\
ma|di|wo|do|vr|za|zo\n\
ma|di|wo|do|vr|za|zo\n\
a.m.|p.m.\n\
EEEE d MMMM y\n\
d MMMM y\n\
d MMM y\n\
d/MM/y\n\
MMMM y\n\
H\n\
h:mm a\n\
HH:mm\n\
{1} 'om' {0}|{1} 'om' {0}|{1}, {0}|{1}, {0}\n\
gisteren|vandaag|morgen\n\
nu\n\
vorige maand|volgende maand\n\
vorig jaar|volgend jaar\n\
{0} seconde geleden|{0} seconden geleden\n\
over {0} seconde|over {0} seconden\n\
{0} minuut geleden|{0} minuten geleden\n\
over {0} minuut|over {0} minuten\n\
{0} uur geleden\n\
over {0} uur\n\
{0} dag geleden|{0} dagen geleden\n\
over {0} dag|over {0} dagen\n\
{0} week geleden|{0} weken geleden\n\
over {0} week|over {0} weken\n\
{0} maand geleden|{0} maanden geleden\n\
over {0} maand|over {0} maanden\n\
{0} jaar geleden\n\
over {0} jaar",
);

/// Norwegian Nynorsk, `nn`.
pub static NN: Language = Language(
    "\
nn\n\
Latn\n\
NO\n\
0\n\
,\n\
\u{a0}\n\
,|\u{a0}\n\
−\n\
NaN\n\
3331\n\
0\u{a0}%\n\
0\u{a0}¤;-0\u{a0}¤\n\
AUDAUD|BRLBRL|CADCAD|CNYCNY|GBPGBP|HKDHKD|ILSILS|INRINR|JPYJPY|KRWKRW|MXNMXN|NOKkr|NZDNZD|PHPPHP|TWDTWD|USDUSD|VNDVND|XAFXAF|XCDXCD|XPFXPF\n\
one:n = 1\n\
januar|februar|mars|april|mai|juni|juli|august|september|oktober|november|desember\n\
\n\
jan.|feb.|mars|apr.|mai|juni|juli|aug.|sep.|okt.|nov.|des.\n\
jan|feb|mar|apr|mai|jun|jul|aug|sep|okt|nov|des\n\
måndag|tysdag|onsdag|torsdag|fredag|laurdag|søndag\n\
\n\
må.|ty.|on.|to.|fr.|la.|sø.\n\
må.|ty.|on.|to.|fr.|la.|sø.\n\
f.m.|e.m.\n\
EEEE d. MMMM y\n\
d. MMMM y\n\
d. MMM y\n\
dd.MM.y\n\
MMMM y\n\
H\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1} 'kl'. {0}|{1} 'kl'. {0}|{1}, {0}|{1}, {0}\n\
i går|i dag|i morgon\n\
no\n\
førre månad|neste månad\n\
i fjor|neste år\n\
for {0} sekund sidan\n\
om {0} sekund|om {0}\u{a0}sekund\n\
for {0} minutt sidan\n\
om {0} minutt\n\
for {0} time sidan|for {0} timar sidan\n\
om {0} time|om {0} timar\n\
for {0} døgn sidan\n\
om {0} døgn\n\
for {0} veke sidan|for {0} veker sidan\n\
om {0} veke|om {0} veker\n\
for {0} månad sidan|for {0} månadar sidan\n\
om {0} månad|om {0} månadar\n\
for {0} år sidan\n\
om {0} år",
);

/// Punjabi, `pa`.
pub static PA: Language = Language(
    "\
pa\n\
Guru\n\
IN\n\
0\n\
.\n\
,\n\
.|,\n\
-\n\
NaN\n\
2221\n\
0%\n\
¤0\n\
PHPPHP|THB฿\n\
one:n = 0..1\n\
ਜਨਵਰੀ|ਫ਼ਰਵਰੀ|ਮਾਰਚ|ਅਪ੍ਰੈਲ|ਮਈ|ਜੂਨ|ਜੁਲਾਈ|ਅਗਸਤ|ਸਤੰਬਰ|ਅਕਤੂਬਰ|ਨਵੰਬਰ|ਦਸੰਬਰ\n\
\n\
ਜਨ|ਫ਼ਰ|ਮਾਰਚ|ਅਪ੍ਰੈ|ਮਈ|ਜੂਨ|ਜੁਲਾ|ਅਗ|ਸਤੰ|ਅਕਤੂ|ਨਵੰ|ਦਸੰ\n\
\n\
ਸੋਮਵਾਰ|ਮੰਗਲਵਾਰ|ਬੁੱਧਵਾਰ|ਵੀਰਵਾਰ|ਸ਼ੁੱਕਰਵਾਰ|ਸ਼ਨੀਵਾਰ|ਐਤਵਾਰ\n\
\n\
ਸੋਮ|ਮੰਗਲ|ਬੁੱਧ|ਵੀਰ|ਸ਼ੁੱਕਰ|ਸ਼ਨੀ|ਐਤ\n\
ਸੋਮ|ਮੰਗ|ਬੁੱਧ|ਵੀਰ|ਸ਼ੁੱਕ|ਸ਼ਨੀ|ਐਤ\n\
AM|PM\n\
EEEE, d MMMM y\n\
d MMMM y\n\
d MMM y\n\
d/M/yy\n\
MMMM y\n\
h\n\
h:mm a\n\
HH:mm\n\
{1} {0}|{1} {0}|{1}, {0}|{1}, {0}\n\
ਬੀਤਿਆ ਕੱਲ੍ਹ|ਅੱਜ|ਭਲਕੇ\n\
ਹੁਣ\n\
ਪਿਛਲਾ ਮਹੀਨਾ|ਅਗਲਾ ਮਹੀਨਾ\n\
ਪਿਛਲਾ ਸਾਲ|ਅਗਲਾ ਸਾਲ\n\
{0} ਸਕਿੰਟ ਪਹਿਲਾਂ\n\
{0} ਸਕਿੰਟ ਵਿੱਚ|{0} ਸਕਿੰਟਾਂ ਵਿੱਚ\n\
{0} ਮਿੰਟ ਪਹਿਲਾਂ\n\
{0} ਮਿੰਟ ਵਿੱਚ|{0} ਮਿੰਟਾਂ ਵਿੱਚ\n\
{0} ਘੰਟਾ ਪਹਿਲਾਂ|{0} ਘੰਟੇ ਪਹਿਲਾਂ\n\
{0} ਘੰਟੇ ਵਿੱਚ|{0} ਘੰਟਿਆਂ ਵਿੱਚ\n\
{0} ਦਿਨ ਪਹਿਲਾਂ\n\
{0} ਦਿਨ ਵਿੱਚ|{0} ਦਿਨਾਂ ਵਿੱਚ\n\
{0} ਹਫ਼ਤਾ ਪਹਿਲਾਂ|{0} ਹਫ਼ਤੇ ਪਹਿਲਾਂ\n\
{0} ਹਫ਼ਤੇ ਵਿੱਚ|{0} ਹਫ਼ਤਿਆਂ ਵਿੱਚ\n\
{0} ਮਹੀਨਾ ਪਹਿਲਾਂ|{0} ਮਹੀਨੇ ਪਹਿਲਾਂ\n\
{0} ਮਹੀਨੇ ਵਿੱਚ|{0} ਮਹੀਨਿਆਂ ਵਿੱਚ\n\
{0} ਸਾਲ ਪਹਿਲਾਂ\n\
{0} ਸਾਲ ਵਿੱਚ|{0} ਸਾਲਾਂ ਵਿੱਚ",
);

/// Polish, `pl`.
pub static PL: Language = Language(
    "\
pl\n\
Latn\n\
PL\n\
0\n\
,\n\
\u{a0}\n\
,|\u{a0}\n\
-\n\
NaN\n\
3332\n\
0%\n\
0\u{a0}¤\n\
AUDAUD|CADCAD|CNYCNY|GBPGBP|HKDHKD|ILSILS|INRINR|JPYJPY|KRWKRW|MXNMXN|NZDNZD|PHPPHP|PLNzł|TWDTWD|USDUSD|VNDVND|XCGXCG\n\
one:i = 1 and v = 0|few:v = 0 and i % 10 = 2..4 and i % 100 != 12..14|many:v = 0 and i != 1 and i % 10 = 0..1 or v = 0 and i % 10 = 5..9 or v = 0 and i % 100 = 12..14\n\
stycznia|lutego|marca|kwietnia|maja|czerwca|lipca|sierpnia|września|października|listopada|grudnia\n\
styczeń|luty|marzec|kwiecień|maj|czerwiec|lipiec|sierpień|wrzesień|październik|listopad|grudzień\n\
sty|lut|mar|kwi|maj|cze|lip|sie|wrz|paź|lis|gru\n\
\n\
poniedziałek|wtorek|środa|czwartek|piątek|sobota|niedziela\n\
\n\
pon.|wt.|śr.|czw.|pt.|sob.|niedz.\n\
pon|wto|śro|czw|pią|sob|nie\n\
AM|PM\n\
EEEE, d MMMM y\n\
d MMMM y\n\
d MMM y\n\
d.MM.y\n\
LLLL y\n\
H\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1} {0}|{1} {0}|{1}, {0}|{1}, {0}\n\
wczoraj|dzisiaj|jutro\n\
teraz\n\
w zeszłym miesiącu|w przyszłym miesiącu\n\
w zeszłym roku|w przyszłym roku\n\
{0} sekundę temu|{0} sekundy temu|{0} sekund temu|{0} sekundy temu\n\
za {0} sekundę|za {0} sekundy|za {0} sekund|za {0} sekundy\n\
{0} minutę temu|{0} minuty temu|{0} minut temu|{0} minuty temu\n\
za {0} minutę|za {0} minuty|za {0} minut|za {0} minuty\n\
{0} godzinę temu|{0} godziny temu|{0} godzin temu|{0} godziny temu\n\
za {0} godzinę|za {0} godziny|za {0} godzin|za {0} godziny\n\
{0} dzień temu|{0} dni temu|{0} dni temu|{0} dnia temu\n\
za {0} dzień|za {0} dni|za {0} dni|za {0} dnia\n\
{0} tydzień temu|{0} tygodnie temu|{0} tygodni temu|{0} tygodnia temu\n\
za {0} tydzień|za {0} tygodnie|za {0} tygodni|za {0} tygodnia\n\
{0} miesiąc temu|{0} miesiące temu|{0} miesięcy temu|{0} miesiąca temu\n\
za {0} miesiąc|za {0} miesiące|za {0} miesięcy|za {0} miesiąca\n\
{0} rok temu|{0} lata temu|{0} lat temu|{0} roku temu\n\
za {0} rok|za {0} lata|za {0} lat|za {0} roku",
);

/// Portuguese, `pt`.
pub static PT: Language = Language(
    "\
pt\n\
Latn\n\
BR\n\
0\n\
,\n\
.\n\
,|.\n\
-\n\
NaN\n\
3331\n\
0%\n\
¤\u{a0}0\n\
AUDAU$|PHPPHP|PTEEsc.|THB฿\n\
one:i = 0..1|many:e = 0 and i != 0 and i % 1000000 = 0 and v = 0 or e != 0..5\n\
janeiro|fevereiro|março|abril|maio|junho|julho|agosto|setembro|outubro|novembro|dezembro\n\
\n\
jan.|fev.|mar.|abr.|mai.|jun.|jul.|ago.|set.|out.|nov.|dez.\n\
\n\
segunda-feira|terça-feira|quarta-feira|quinta-feira|sexta-feira|sábado|domingo\n\
\n\
seg.|ter.|qua.|qui.|sex.|sáb.|dom.\n\
seg.|ter.|qua.|qui.|sex.|sáb.|dom.\n\
AM|PM\n\
EEEE, d 'de' MMMM 'de' y\n\
d 'de' MMMM 'de' y\n\
d 'de' MMM 'de' y\n\
dd/MM/y\n\
MMMM 'de' y\n\
H\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1} 'às' {0}|{1} 'às' {0}|{1}, {0}|{1}, {0}\n\
ontem|hoje|amanhã\n\
agora\n\
mês passado|próximo mês\n\
ano passado|próximo ano\n\
há {0} segundo|há {0} segundos|há {0} segundos\n\
em {0} segundo|em {0} segundos|em {0} segundos\n\
há {0} minuto|há {0} minutos|há {0} minutos\n\
em {0} minuto|em {0} minutos|em {0} minutos\n\
há {0} hora|há {0} horas|há {0} horas\n\
em {0} hora|em {0} horas|em {0} horas\n\
há {0} dia|há {0} dias|há {0} dias\n\
em {0} dia|em {0} dias|em {0} dias\n\
há {0} semana|há {0} semanas|há {0} semanas\n\
em {0} semana|em {0} semanas|em {0} semanas\n\
há {0} mês|há {0} meses|há {0} meses\n\
em {0} mês|em {0} meses|em {0} meses\n\
há {0} ano|há {0} anos|há {0} anos\n\
em {0} ano|em {0} anos|em {0} anos",
);

/// European Portuguese, `pt-PT`.
pub static PT_PT: Language = Language(
    "\
pt-PT\n\
Latn\n\
PT\n\
0\n\
,\n\
\u{a0}\n\
,|\u{a0}\n\
-\n\
NaN\n\
3332\n\
0%\n\
0\u{a0}¤\n\
AUDAU$|PHPPHP|PTE\u{200b}|THB฿\n\
one:i = 1 and v = 0|many:e = 0 and i != 0 and i % 1000000 = 0 and v = 0 or e != 0..5\n\
janeiro|fevereiro|março|abril|maio|junho|julho|agosto|setembro|outubro|novembro|dezembro\n\
\n\
jan.|fev.|mar.|abr.|mai.|jun.|jul.|ago.|set.|out.|nov.|dez.\n\
\n\
segunda-feira|terça-feira|quarta-feira|quinta-feira|sexta-feira|sábado|domingo\n\
\n\
segunda|terça|quarta|quinta|sexta|sábado|domingo\n\
seg.|ter.|qua.|qui.|sex.|sáb.|dom.\n\
a.m.|p.m.\n\
EEEE, d 'de' MMMM 'de' y\n\
d 'de' MMMM 'de' y\n\
dd/MM/y\n\
dd/MM/yy\n\
MMMM 'de' y\n\
H\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1} 'às' {0}|{1} 'às' {0}|{1}, {0}|{1}, {0}\n\
ontem|hoje|amanhã\n\
agora\n\
mês passado|próximo mês\n\
ano passado|próximo ano\n\
há {0} segundo|há {0} segundos|há {0} segundos\n\
dentro de {0} segundo|dentro de {0} segundos|dentro de {0} segundos\n\
há {0} minuto|há {0} minutos|há {0} minutos\n\
dentro de {0} minuto|dentro de {0} minutos|dentro de {0} minutos\n\
há {0} hora|há {0} horas|há {0} horas\n\
dentro de {0} hora|dentro de {0} horas|dentro de {0} horas\n\
há {0} dia|há {0} dias|há {0} dias\n\
dentro de {0} dia|dentro de {0} dias|dentro de {0} dias\n\
há {0} semana|há {0} semanas|há {0} semanas\n\
dentro de {0} semana|dentro de {0} semanas|dentro de {0} semanas\n\
há {0} mês|há {0} meses|há {0} meses\n\
dentro de {0} mês|dentro de {0} meses|dentro de {0} meses\n\
há {0} ano|há {0} anos|há {0} anos\n\
dentro de {0} ano|dentro de {0} anos|dentro de {0} anos",
);

/// Romanian, `ro`.
pub static RO: Language = Language(
    "\
ro\n\
Latn\n\
RO\n\
0\n\
,\n\
.\n\
,|.\n\
-\n\
NaN\n\
3331\n\
0\u{a0}%\n\
0\u{a0}¤\n\
AUDAUD|BRLBRL|CADCAD|CNYCNY|EUREUR|GBPGBP|HKDHKD|ILSILS|INRINR|JPYJPY|KRWKRW|MXNMXN|NZDNZD|PHPPHP|TWDTWD|USDUSD|VNDVND|XCDXCD\n\
one:i = 1 and v = 0|few:v != 0 or n = 0 or n != 1 and n % 100 = 1..19\n\
ianuarie|februarie|martie|aprilie|mai|iunie|iulie|august|septembrie|octombrie|noiembrie|decembrie\n\
\n\
ian.|feb.|mar.|apr.|mai|iun.|iul.|aug.|sept.|oct.|nov.|dec.\n\
\n\
luni|marți|miercuri|joi|vineri|sâmbătă|duminică\n\
\n\
lun.|mar.|mie.|joi|vin.|sâm.|dum.\n\
lu.|ma.|mi.|joi|vi.|sâ.|du.\n\
a.m.|p.m.\n\
EEEE, d MMMM y\n\
d MMMM y\n\
d MMM y\n\
dd.MM.y\n\
MMMM y\n\
H\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1} 'la' {0}|{1} 'la' {0}|{1}, {0}|{1}, {0}\n\
ieri|azi|mâine\n\
acum\n\
luna trecută|luna viitoare\n\
anul trecut|anul viitor\n\
acum {0} secundă|acum {0} secunde|acum {0} de secunde\n\
peste {0} secundă|peste {0} secunde|peste {0} de secunde\n\
acum {0} minut|acum {0} minute|acum {0} de minute\n\
peste {0} minut|peste {0} minute|peste {0} de minute\n\
acum {0} oră|acum {0} ore|acum {0} de ore\n\
peste {0} oră|peste {0} ore|peste {0} de ore\n\
acum {0} zi|acum {0} zile|acum {0} de zile\n\
peste {0} zi|peste {0} zile|peste {0} de zile\n\
acum {0} săptămână|acum {0} săptămâni|acum {0} de săptămâni\n\
peste {0} săptămână|peste {0} săptămâni|peste {0} de săptămâni\n\
acum {0} lună|acum {0} luni|acum {0} de luni\n\
peste {0} lună|peste {0} luni|peste {0} de luni\n\
acum {0} an|acum {0} ani|acum {0} de ani\n\
peste {0} an|peste {0} ani|peste {0} de ani",
);

/// Russian, `ru`.
pub static RU: Language = Language(
    "\
ru\n\
Cyrl\n\
RU\n\
0\n\
,\n\
\u{a0}\n\
,|\u{a0}\n\
-\n\
не\u{a0}число\n\
3331\n\
0\u{a0}%\n\
0\u{a0}¤\n\
JPY¥|PHPPHP|RUB₽|RURр.|THB฿|TMTТМТ|UAH₴|USD$|XCGCg\n\
one:v = 0 and i % 10 = 1 and i % 100 != 11|few:v = 0 and i % 10 = 2..4 and i % 100 != 12..14|many:v = 0 and i % 10 = 0 or v = 0 and i % 10 = 5..9 or v = 0 and i % 100 = 11..14\n\
января|февраля|марта|апреля|мая|июня|июля|августа|сентября|октября|ноября|декабря\n\
январь|февраль|март|апрель|май|июнь|июль|август|сентябрь|октябрь|ноябрь|декабрь\n\
янв.|февр.|мар.|апр.|мая|июн.|июл.|авг.|сент.|окт.|нояб.|дек.\n\
янв.|февр.|март|апр.|май|июнь|июль|авг.|сент.|окт.|нояб.|дек.\n\
понедельник|вторник|среда|четверг|пятница|суббота|воскресенье\n\
\n\
пн|вт|ср|чт|пт|сб|вс\n\
пн|вт|ср|чт|пт|сб|вс\n\
AM|PM\n\
EEEE, d MMMM y\u{202f}'г'.\n\
d MMMM y\u{202f}'г'.\n\
d MMM y\u{202f}'г'.\n\
dd.MM.y\n\
LLLL y\u{202f}'г'.\n\
H\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1} 'в' {0}|{1} 'в' {0}|{1}, {0}|{1}, {0}\n\
вчера|сегодня|завтра\n\
сейчас\n\
в прошлом месяце|в следующем месяце\n\
в прошлом году|в следующем году\n\
{0} секунду назад|{0} секунды назад|{0} секунд назад|{0} секунды назад\n\
через {0} секунду|через {0} секунды|через {0} секунд|через {0} секунды\n\
{0} минуту назад|{0} минуты назад|{0} минут назад|{0} минуты назад\n\
через {0} минуту|через {0} минуты|через {0} минут|через {0} минуты\n\
{0} час назад|{0} часа назад|{0} часов назад|{0} часа назад\n\
через {0} час|через {0} часа|через {0} часов|через {0} часа\n\
{0} день назад|{0} дня назад|{0} дней назад|{0} дня назад\n\
через {0} день|через {0} дня|через {0} дней|через {0} дня\n\
{0} неделю назад|{0} недели назад|{0} недель назад|{0} недели назад\n\
через {0} неделю|через {0} недели|через {0} недель|через {0} недели\n\
{0} месяц назад|{0} месяца назад|{0} месяцев назад|{0} месяца назад\n\
через {0} месяц|через {0} месяца|через {0} месяцев|через {0} месяца\n\
{0} год назад|{0} года назад|{0} лет назад|{0} года назад\n\
через {0} год|через {0} года|через {0} лет|через {0} года",
);

/// Slovak, `sk`.
pub static SK: Language = Language(
    "\
sk\n\
Latn\n\
SK\n\
0\n\
,\n\
\u{a0}\n\
,|\u{a0}\n\
-\n\
NaN\n\
3331\n\
0\u{a0}%\n\
0\u{a0}¤\n\
AUDAUD|BRLBRL|CADCAD|CNYCNY|GBPGBP|HKDHKD|ILSNIS|INRINR|JPYJPY|KRWKRW|NZDNZD|PHPPHP|TWDTWD|USDUSD|VNDVND|XCGCg\n\
one:i = 1 and v = 0|few:i = 2..4 and v = 0|many:v != 0\n\
januára|februára|marca|apríla|mája|júna|júla|augusta|septembra|októbra|novembra|decembra\n\
január|február|marec|apríl|máj|jún|júl|august|september|október|november|december\n\
jan|feb|mar|apr|máj|jún|júl|aug|sep|okt|nov|dec\n\
\n\
pondelok|utorok|streda|štvrtok|piatok|sobota|nedeľa\n\
\n\
po|ut|st|št|pi|so|ne\n\
po|ut|st|št|pi|so|ne\n\
AM|PM\n\
EEEE d. MMMM y\n\
d. MMMM y\n\
d. M. y\n\
d. M. y\n\
LLLL y\n\
H\n\
h:mm\u{202f}a\n\
H:mm\n\
{1} 'o' {0}|{1} 'o' {0}|{1}, {0}|{1} {0}\n\
včera|dnes|zajtra\n\
teraz\n\
minulý mesiac|budúci mesiac\n\
minulý rok|budúci rok\n\
pred {0} sekundou|pred {0} sekundami|pred {0} sekundy|pred {0} sekundami\n\
o {0} sekundu|o {0} sekundy|o {0} sekundy|o {0} sekúnd\n\
pred {0} minútou|pred {0} minútami|pred {0} minúty|pred {0} minútami\n\
o {0} minútu|o {0} minúty|o {0} minúty|o {0} minút\n\
pred {0} hodinou|pred {0} hodinami|pred {0} hodinou|pred {0} hodinami\n\
o {0} hodinu|o {0} hodiny|o {0} hodiny|o {0} hodín\n\
pred {0} dňom|pred {0} dňami|pred {0} dňa|pred {0} dňami\n\
o {0} deň|o {0} dni|o {0} dňa|o {0} dní\n\
pred {0} týždňom|pred {0} týždňami|pred {0} týždňa|pred {0} týždňami\n\
o {0} týždeň|o {0} týždne|o {0} týždňa|o {0} týždňov\n\
pred {0} mesiacom|pred {0} mesiacmi|pred {0} mesiaca|pred {0} mesiacmi\n\
o {0} mesiac|o {0} mesiace|o {0} mesiaca|o {0} mesiacov\n\
pred {0} rokom|pred {0} rokmi|pred {0} roka|pred {0} rokmi\n\
o {0} rok|o {0} roky|o {0} roka|o {0} rokov",
);

/// Slovenian, `sl`.
pub static SL: Language = Language(
    "\
sl\n\
Latn\n\
SI\n\
0\n\
,\n\
.\n\
,|.\n\
−\n\
NaN\n\
3332\n\
0\u{a0}%\n\
0\u{a0}¤\n\
AUDAUD|BRLBRL|CADCAD|GBPGBP|JPY¥|MXNMXN|NZDNZD|PHPPHP|TWDTWD|USD$|XCDXCD\n\
one:v = 0 and i % 100 = 1|two:v = 0 and i % 100 = 2|few:v = 0 and i % 100 = 3..4 or v != 0\n\
januar|februar|marec|april|maj|junij|julij|avgust|september|oktober|november|december\n\
\n\
jan.|feb.|mar.|apr.|maj|jun.|jul.|avg.|sep.|okt.|nov.|dec.\n\
\n\
ponedeljek|torek|sreda|četrtek|petek|sobota|nedelja\n\
\n\
pon.|tor.|sre.|čet.|pet.|sob.|ned.\n\
pon.|tor.|sre.|čet.|pet.|sob.|ned.\n\
dop.|pop.\n\
EEEE, d. MMMM y\n\
d. MMMM y\n\
d. MMM y\n\
d. M. y\n\
MMMM y\n\
H\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1} 'ob' {0}|{1} 'ob' {0}|{1}, {0}|{1}, {0}\n\
včeraj|danes|jutri\n\
zdaj\n\
prejšnji mesec|naslednji mesec\n\
lani|naslednje leto\n\
pred {0} sekundo|pred {0} sekundama|pred {0} sekundami|pred {0} sekundami\n\
čez {0} sekundo|čez {0} sekundi|čez {0} sekunde|čez {0} sekund\n\
pred {0} minuto|pred {0} minutama|pred {0} minutami|pred {0} minutami\n\
čez {0} minuto|čez {0} minuti|čez {0} minute|čez {0} minut\n\
pred {0} uro|pred {0} urama|pred {0} urami|pred {0} urami\n\
čez {0} uro|čez {0} uri|čez {0} ure|čez {0} ur\n\
pred {0} dnevom|pred {0} dnevoma|pred {0} dnevi|pred {0} dnevi\n\
čez {0} dan|čez {0} dneva|čez {0} dni|čez {0} dni\n\
pred {0} tednom|pred {0} tednoma|pred {0} tedni|pred {0} tedni\n\
čez {0} teden|čez {0} tedna|čez {0} tedne|čez {0} tednov\n\
pred {0} mesecem|pred {0} mesecema|pred {0} meseci|pred {0} meseci\n\
čez {0} mesec|čez {0} meseca|čez {0} mesece|čez {0} mesecev\n\
pred {0} letom|pred {0} letoma|pred {0} leti|pred {0} leti\n\
čez {0} leto|čez {0} leti|čez {0} leta|čez {0} let",
);

/// Albanian, `sq`.
pub static SQ: Language = Language(
    "\
sq\n\
Latn\n\
AL\n\
0\n\
,\n\
\u{a0}\n\
,|\u{a0}\n\
-\n\
NaN\n\
3332\n\
0%\n\
0\u{a0}¤\n\
ALLLekë|BRLBRL|PHPPHP|THB฿|XCGANG\n\
one:n = 1\n\
janar|shkurt|mars|prill|maj|qershor|korrik|gusht|shtator|tetor|nëntor|dhjetor\n\
\n\
jan|shk|mar|pri|maj|qer|korr|gush|sht|tet|nën|dhj\n\
\n\
e hënë|e martë|e mërkurë|e enjte|e premte|e shtunë|e diel\n\
\n\
hën|mar|mër|enj|pre|sht|die\n\
hën|mar|mër|enj|pre|sht|die\n\
p.d.|m.d.\n\
EEEE, d MMMM y\n\
d MMMM y\n\
d MMM y\n\
d.M.yy\n\
MMMM y\n\
h\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1} 'në' {0}|{1} 'në' {0}|{1}, {0}|{1}, {0}\n\
dje|sot|nesër\n\
tani\n\
muajin e kaluar|muajin e ardhshëm\n\
vjet|mot\n\
{0} sekondë më parë|{0} sekonda më parë\n\
pas {0} sekonde|pas {0} sekondash\n\
{0} minutë më parë|{0} minuta më parë\n\
pas {0} minute|pas {0} minutash\n\
{0} orë më parë\n\
pas {0} ore|pas {0} orësh\n\
{0} ditë më parë\n\
pas {0} dite|pas {0} ditësh\n\
{0} javë më parë\n\
pas {0} jave|pas {0} javësh\n\
{0} muaj më parë\n\
pas {0} muaji|pas {0} muajsh\n\
{0} vit më parë|{0} vjet më parë\n\
pas {0} viti|pas {0} vjetësh",
);

/// Serbian, `sr`.
pub static SR: Language = Language(
    "\
sr\n\
Cyrl\n\
RS\n\
0\n\
,\n\
.\n\
,|.\n\
-\n\
NaN\n\
3331\n\
0%\n\
0\u{a0}¤\n\
AUDAUD|BAMКМ|JPY¥|KRWKRW|NZDNZD|PHPPHP|VNDVND\n\
one:v = 0 and i % 10 = 1 and i % 100 != 11 or f % 10 = 1 and f % 100 != 11|few:v = 0 and i % 10 = 2..4 and i % 100 != 12..14 or f % 10 = 2..4 and f % 100 != 12..14\n\
јануар|фебруар|март|април|мај|јун|јул|август|септембар|октобар|новембар|децембар\n\
\n\
јан|феб|мар|апр|мај|јун|јул|авг|сеп|окт|нов|дец\n\
\n\
понедељак|уторак|среда|четвртак|петак|субота|недеља\n\
\n\
пон|уто|сре|чет|пет|суб|нед\n\
по|ут|ср|че|пе|су|не\n\
AM|PM\n\
EEEE, d. MMMM y.\n\
d. MMMM y.\n\
d. M. y.\n\
d. M. y.\n\
MMMM y.\n\
H\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1} {0}|{1} {0}|{1} {0}|{1} {0}\n\
јуче|данас|сутра\n\
сада\n\
прошлог месеца|следећег месеца\n\
прошле године|следеће године\n\
пре {0} секунде|пре {0} секунде|пре {0} секунди\n\
за {0} секунду|за {0} секунде|за {0} секунди\n\
пре {0} минута\n\
за {0} минут|за {0} минута|за {0} минута\n\
пре {0} сата|пре {0} сата|пре {0} сати\n\
за {0} сат|за {0} сата|за {0} сати\n\
пре {0} дана\n\
за {0} дан|за {0} дана|за {0} дана\n\
пре {0} недеље|пре {0} недеље|пре {0} недеља\n\
за {0} недељу|за {0} недеље|за {0} недеља\n\
пре {0} месеца|пре {0} месеца|пре {0} месеци\n\
за {0} месец|за {0} месеца|за {0} месеци\n\
пре {0} године|пре {0} године|пре {0} година\n\
за {0} годину|за {0} године|за {0} година",
);

/// Serbian in Latin script, `sr-Latn`.
pub static SR_LATN: Language = Language(
    "\
sr-Latn\n\
Latn\n\
RS\n\
0\n\
,\n\
.\n\
,|.\n\
-\n\
NaN\n\
3331\n\
0%\n\
0\u{a0}¤\n\
AUDAUD|BAMKM|JPY¥|KRWKRW|NZDNZD|PHPPHP|VNDVND\n\
one:v = 0 and i % 10 = 1 and i % 100 != 11 or f % 10 = 1 and f % 100 != 11|few:v = 0 and i % 10 = 2..4 and i % 100 != 12..14 or f % 10 = 2..4 and f % 100 != 12..14\n\
januar|februar|mart|april|maj|jun|jul|avgust|septembar|oktobar|novembar|decembar\n\
\n\
jan|feb|mar|apr|maj|jun|jul|avg|sep|okt|nov|dec\n\
\n\
ponedeljak|utorak|sreda|četvrtak|petak|subota|nedelja\n\
\n\
pon|uto|sre|čet|pet|sub|ned\n\
po|ut|sr|če|pe|su|ne\n\
AM|PM\n\
EEEE, d. MMMM y.\n\
d. MMMM y.\n\
d. M. y.\n\
d. M. y.\n\
MMMM y.\n\
H\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1} {0}|{1} {0}|{1} {0}|{1} {0}\n\
juče|danas|sutra\n\
sada\n\
prošlog meseca|sledećeg meseca\n\
prošle godine|sledeće godine\n\
pre {0} sekunde|pre {0} sekunde|pre {0} sekundi\n\
za {0} sekundu|za {0} sekunde|za {0} sekundi\n\
pre {0} minuta\n\
za {0} minut|za {0} minuta|za {0} minuta\n\
pre {0} sata|pre {0} sata|pre {0} sati\n\
za {0} sat|za {0} sata|za {0} sati\n\
pre {0} dana\n\
za {0} dan|za {0} dana|za {0} dana\n\
pre {0} nedelje|pre {0} nedelje|pre {0} nedelja\n\
za {0} nedelju|za {0} nedelje|za {0} nedelja\n\
pre {0} meseca|pre {0} meseca|pre {0} meseci\n\
za {0} mesec|za {0} meseca|za {0} meseci\n\
pre {0} godine|pre {0} godine|pre {0} godina\n\
za {0} godinu|za {0} godine|za {0} godina",
);

/// Swedish, `sv`.
pub static SV: Language = Language(
    "\
sv\n\
Latn\n\
SE\n\
0\n\
,\n\
\u{a0}\n\
,|\u{a0}\n\
−\n\
NaN\n\
3331\n\
0\u{a0}%\n\
0\u{a0}¤\n\
AUDAUD|BBDBds$|BMDBM$|BRLBR$|BSDBS$|BZDBZ$|CNYCNY|DKKDkr|DOPRD$|EEKEkr|EGPEG£|GBPGBP|HKDHKD|IEPIE£|INRINR|ISKIkr|JMDJM$|JPYJPY|KRWKRW|NOKNkr|NZDNZD|PHPPHP|SEKkr|TWDTWD|VNDVND|XCGXCG\n\
one:i = 1 and v = 0\n\
januari|februari|mars|april|maj|juni|juli|augusti|september|oktober|november|december\n\
\n\
jan.|feb.|mars|apr.|maj|juni|juli|aug.|sep.|okt.|nov.|dec.\n\
\n\
måndag|tisdag|onsdag|torsdag|fredag|lördag|söndag\n\
\n\
mån|tis|ons|tors|fre|lör|sön\n\
må|ti|on|to|fr|lö|sö\n\
fm|em\n\
EEEE d MMMM y\n\
d MMMM y\n\
d MMM y\n\
y-MM-dd\n\
MMMM y\n\
H\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1} 'kl'. {0}|{1} 'kl'. {0}|{1} {0}|{1} {0}\n\
i går|i dag|i morgon\n\
nu\n\
förra månaden|nästa månad\n\
förra året|nästa år\n\
för {0} sekund sedan|för {0} sekunder sedan\n\
om {0} sekund|om {0} sekunder\n\
för {0} minut sedan|för {0} minuter sedan\n\
om {0} minut|om {0} minuter\n\
för {0} timme sedan|för {0} timmar sedan\n\
om {0} timme|om {0} timmar\n\
för {0} dag sedan|för {0} dagar sedan\n\
om {0} dag|om {0} dagar\n\
för {0} vecka sedan|för {0} veckor sedan\n\
om {0} vecka|om {0} veckor\n\
för {0} månad sedan|för {0} månader sedan\n\
om {0} månad|om {0} månader\n\
för {0} år sedan\n\
om {0} år",
);

/// Swahili, `sw`.
pub static SW: Language = Language(
    "\
sw\n\
Latn\n\
TZ\n\
0\n\
.\n\
,\n\
.|,\n\
-\n\
NaN\n\
3331\n\
0%\n\
¤\u{a0}0\n\
KESKsh|PHPPHP|THB฿|TZSTSh\n\
one:i = 1 and v = 0\n\
Januari|Februari|Machi|Aprili|Mei|Juni|Julai|Agosti|Septemba|Oktoba|Novemba|Desemba\n\
\n\
Jan|Feb|Mac|Apr|Mei|Jun|Jul|Ago|Sep|Okt|Nov|Des\n\
\n\
Jumatatu|Jumanne|Jumatano|Alhamisi|Ijumaa|Jumamosi|Jumapili\n\
\n\
Jumatatu|Jumanne|Jumatano|Alhamisi|Ijumaa|Jumamosi|Jumapili\n\
Jumatatu|Jumanne|Jumatano|Alhamisi|Ijumaa|Jumamosi|Jumapili\n\
AM|PM\n\
EEEE, d MMMM y\n\
d MMMM y\n\
d MMM y\n\
dd/MM/y\n\
MMMM y\n\
H\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1}, {0}|{1}, {0}|{1}, {0}|{1}, {0}\n\
jana|leo|kesho\n\
sasa hivi\n\
mwezi uliopita|mwezi ujao\n\
mwaka uliopita|mwaka ujao\n\
Sekunde {0} iliyopita|Sekunde {0} zilizopita\n\
baada ya sekunde {0}\n\
dakika {0} iliyopita|dakika {0} zilizopita\n\
baada ya dakika {0}\n\
saa {0} iliyopita|saa {0} zilizopita\n\
baada ya saa {0}\n\
siku {0} iliyopita|siku {0} zilizopita\n\
baada ya siku {0}\n\
wiki {0} iliyopita|wiki {0} zilizopita\n\
baada ya wiki {0}\n\
mwezi {0} uliopita|miezi {0} iliyopita\n\
baada ya mwezi {0}|baada ya miezi {0}\n\
mwaka {0} uliopita|miaka {0} iliyopita\n\
baada ya mwaka {0}|baada ya miaka {0}",
);

/// Tamil, `ta`.
pub static TA: Language = Language(
    "\
ta\n\
Taml\n\
IN\n\
0\n\
.\n\
,\n\
.|,\n\
-\n\
NaN\n\
2221\n\
0%\n\
¤0\n\
JPY¥|PHPPHP|THB฿|USD$\n\
one:n = 1\n\
ஜனவரி|பிப்ரவரி|மார்ச்|ஏப்ரல்|மே|ஜூன்|ஜூலை|ஆகஸ்ட்|செப்டம்பர்|அக்டோபர்|நவம்பர்|டிசம்பர்\n\
\n\
ஜன.|பிப்.|மார்.|ஏப்.|மே|ஜூன்|ஜூலை|ஆக.|செப்.|அக்.|நவ.|டிச.\n\
\n\
திங்கள்|செவ்வாய்|புதன்|வியாழன்|வெள்ளி|சனி|ஞாயிறு\n\
\n\
திங்.|செவ்.|புத.|வியா.|வெள்.|சனி|ஞாயி.\n\
தி|செ|பு|வி|வெ|ச|ஞா\n\
AM|PM\n\
EEEE, d MMMM, y\n\
d MMMM, y\n\
d MMM, y\n\
d/M/yy\n\
MMMM y\n\
h\n\
h:mm a\n\
HH:mm\n\
{1} அன்று {0}|{1} அன்று {0}|{1}, {0}|{1}, {0}\n\
நேற்று|இன்று|நாளை\n\
இப்போது\n\
கடந்த மாதம்|அடுத்த மாதம்\n\
கடந்த ஆண்டு|அடுத்த ஆண்டு\n\
{0} விநாடிக்கு முன்|{0} விநாடிகளுக்கு முன்\n\
{0} விநாடியில்|{0} விநாடிகளில்\n\
{0} நிமிடத்திற்கு முன்|{0} நிமிடங்களுக்கு முன்\n\
{0} நிமிடத்தில்|{0} நிமிடங்களில்\n\
{0} மணிநேரம் முன்\n\
{0} மணிநேரத்தில்\n\
{0} நாளுக்கு முன்|{0} நாட்களுக்கு முன்\n\
{0} நாளில்|{0} நாட்களில்\n\
{0} வாரத்திற்கு முன்|{0} வாரங்களுக்கு முன்\n\
{0} வாரத்தில்|{0} வாரங்களில்\n\
{0} மாதத்துக்கு முன்|{0} மாதங்களுக்கு முன்\n\
{0} மாதத்தில்|{0} மாதங்களில்\n\
{0} ஆண்டிற்கு முன்|{0} ஆண்டுகளுக்கு முன்\n\
{0} ஆண்டில்|{0} ஆண்டுகளில்",
);

/// Telugu, `te`.
pub static TE: Language = Language(
    "\
te\n\
Telu\n\
IN\n\
0\n\
.\n\
,\n\
.|,\n\
-\n\
NaN\n\
2231\n\
0%\n\
¤0\n\
PHPPHP|THB฿|USD$\n\
one:n = 1\n\
జనవరి|ఫిబ్రవరి|మార్చి|ఏప్రిల్|మే|జూన్|జులై|ఆగస్టు|సెప్టెంబర్|అక్టోబర్|నవంబర్|డిసెంబర్\n\
\n\
జన|ఫిబ్ర|మార్చి|ఏప్రి|మే|జూన్|జులై|ఆగ|సెప్టెం|అక్టో|నవం|డిసెం\n\
\n\
సోమవారం|మంగళవారం|బుధవారం|గురువారం|శుక్రవారం|శనివారం|ఆదివారం\n\
\n\
సోమ|మంగళ|బుధ|గురు|శుక్ర|శని|ఆది\n\
సోమ|మం|బుధ|గురు|శుక్ర|శని|ఆది\n\
AM|PM\n\
d, MMMM y, EEEE\n\
d MMMM, y\n\
d MMM, y\n\
dd-MM-yy\n\
MMMM y\n\
h\n\
h:mm a\n\
HH:mm\n\
{1} {0}కి|{1} {0}కి|{1} {0}|{1} {0}\n\
నిన్న|ఈ రోజు|రేపు\n\
ప్రస్తుతం\n\
గత నెల|తదుపరి నెల\n\
గత సంవత్సరం|తదుపరి సంవత్సరం\n\
{0} సెకను క్రితం|{0} సెకన్ల క్రితం\n\
{0} సెకనులో|{0} సెకన్లలో\n\
{0} నిమిషం క్రితం|{0} నిమిషాల క్రితం\n\
{0} నిమిషంలో|{0} నిమిషాల్లో\n\
{0} గంట క్రితం|{0} గంటల క్రితం\n\
{0} గంటలో|{0} గంటల్లో\n\
{0} రోజు క్రితం|{0} రోజుల క్రితం\n\
{0} రోజులో|{0} రోజుల్లో\n\
{0} వారం క్రితం|{0} వారాల క్రితం\n\
{0} వారంలో|{0} వారాల్లో\n\
{0} నెల క్రితం|{0} నెలల క్రితం\n\
{0} నెలలో|{0} నెలల్లో\n\
{0} సంవత్సరం క్రితం|{0} సంవత్సరాల క్రితం\n\
{0} సంవత్సరంలో|{0} సంవత్సరాల్లో",
);

/// Thai, `th`.
pub static TH: Language = Language(
    "\
th\n\
Thai\n\
TH\n\
0\n\
.\n\
,\n\
.|,\n\
-\n\
NaN\n\
3331\n\
0%\n\
¤0\n\
AUDAU$|JPY¥|PHPPHP|THB฿\n\
\n\
มกราคม|กุมภาพันธ์|มีนาคม|เมษายน|พฤษภาคม|มิถุนายน|กรกฎาคม|สิงหาคม|กันยายน|ตุลาคม|พฤศจิกายน|ธันวาคม\n\
\n\
ม.ค.|ก.พ.|มี.ค.|เม.ย.|พ.ค.|มิ.ย.|ก.ค.|ส.ค.|ก.ย.|ต.ค.|พ.ย.|ธ.ค.\n\
\n\
วันจันทร์|วันอังคาร|วันพุธ|วันพฤหัสบดี|วันศุกร์|วันเสาร์|วันอาทิตย์\n\
\n\
จันทร์|อังคาร|พุธ|พฤหัส|ศุกร์|เสาร์|อาทิตย์\n\
จ.|อ.|พ.|พฤ.|ศ.|ส.|อา.\n\
AM|PM\n\
EEEEที่ d MMMM 'ค.ศ.' y\n\
d MMMM 'ค.ศ.' y\n\
d MMM y\n\
d/M/yy\n\
MMMM y\n\
H\n\
h:mm a\n\
HH:mm\n\
{1} เวลา {0}|{1} เวลา {0}|{1} {0}|{1} {0}\n\
เมื่อวาน|วันนี้|พรุ่งนี้\n\
ขณะนี้\n\
เดือนที่แล้ว|เดือนหน้า\n\
ปีที่แล้ว|ปีหน้า\n\
{0} วินาทีที่ผ่านมา\n\
ในอีก {0} วินาที\n\
{0} นาทีที่ผ่านมา\n\
ในอีก {0} นาที\n\
{0} ชั่วโมงที่ผ่านมา\n\
ในอีก {0} ชั่วโมง\n\
{0} วันที่ผ่านมา\n\
ในอีก {0} วัน\n\
{0} สัปดาห์ที่ผ่านมา\n\
ในอีก {0} สัปดาห์\n\
{0} เดือนที่ผ่านมา\n\
ในอีก {0} เดือน\n\
{0} ปีที่แล้ว\n\
ในอีก {0} ปี",
);

/// Turkish, `tr`.
pub static TR: Language = Language(
    "\
tr\n\
Latn\n\
TR\n\
0\n\
,\n\
.\n\
,|.\n\
-\n\
NaN\n\
3331\n\
%0\n\
¤0\n\
AUDAU$|JPY¥|PHPPHP|THB฿|TRY₺|USD$\n\
one:n = 1\n\
Ocak|Şubat|Mart|Nisan|Mayıs|Haziran|Temmuz|Ağustos|Eylül|Ekim|Kasım|Aralık\n\
\n\
Oca|Şub|Mar|Nis|May|Haz|Tem|Ağu|Eyl|Eki|Kas|Ara\n\
\n\
Pazartesi|Salı|Çarşamba|Perşembe|Cuma|Cumartesi|Pazar\n\
\n\
Pzt|Sal|Çar|Per|Cum|Cmt|Paz\n\
Pt|Sa|Ça|Pe|Cu|Ct|Pa\n\
ÖÖ|ÖS\n\
d MMMM y EEEE\n\
d MMMM y\n\
d MMM y\n\
d.MM.y\n\
MMMM y\n\
H\n\
a\u{202f}h:mm\n\
HH:mm\n\
{1} {0}|{1} {0}|{1} {0}|{1} {0}\n\
dün|bugün|yarın\n\
şimdi\n\
geçen ay|gelecek ay\n\
geçen yıl|gelecek yıl\n\
{0} saniye önce\n\
{0} saniye sonra\n\
{0} dakika önce\n\
{0} dakika sonra\n\
{0} saat önce\n\
{0} saat sonra\n\
{0} gün önce\n\
{0} gün sonra\n\
{0} hafta önce\n\
{0} hafta sonra\n\
{0} ay önce\n\
{0} ay sonra\n\
{0} yıl önce\n\
{0} yıl sonra",
);

/// Ukrainian, `uk`.
pub static UK: Language = Language(
    "\
uk\n\
Cyrl\n\
UA\n\
0\n\
,\n\
\u{a0}\n\
,|\u{a0}\n\
-\n\
NaN\n\
3331\n\
0%\n\
0\u{a0}¤\n\
AUDAUD|BRLBRL|CADCAD|CNYCNY|EUREUR|GBPGBP|HKDHKD|ILSILS|INRINR|JPY¥|KRWKRW|MXNMXN|NZDNZD|PHPPHP|TWDTWD|UAH₴|UAKкрб.|USDUSD|VNDVND|XCDXCD\n\
one:v = 0 and i % 10 = 1 and i % 100 != 11|few:v = 0 and i % 10 = 2..4 and i % 100 != 12..14|many:v = 0 and i % 10 = 0 or v = 0 and i % 10 = 5..9 or v = 0 and i % 100 = 11..14\n\
січня|лютого|березня|квітня|травня|червня|липня|серпня|вересня|жовтня|листопада|грудня\n\
січень|лютий|березень|квітень|травень|червень|липень|серпень|вересень|жовтень|листопад|грудень\n\
січ.|лют.|бер.|квіт.|трав.|черв.|лип.|серп.|вер.|жовт.|лист.|груд.\n\
\n\
понеділок|вівторок|середа|четвер|пʼятниця|субота|неділя\n\
\n\
пн|вт|ср|чт|пт|сб|нд\n\
пн|вт|ср|чт|пт|сб|нд\n\
дп|пп\n\
EEEE, d MMMM y\u{202f}'р'.\n\
d MMMM y\u{202f}'р'.\n\
d MMM y\u{202f}'р'.\n\
dd.MM.yy\n\
LLLL y\u{202f}'р'.\n\
H\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1} 'о' {0}|{1} 'о' {0}|{1}, {0}|{1}, {0}\n\
учора|сьогодні|завтра\n\
зараз\n\
минулого місяця|наступного місяця\n\
минулого року|наступного року\n\
{0} секунду тому|{0} секунди тому|{0} секунд тому|{0} секунди тому\n\
через {0} секунду|через {0} секунди|через {0} секунд|через {0} секунди\n\
{0} хвилину тому|{0} хвилини тому|{0} хвилин тому|{0} хвилини тому\n\
через {0} хвилину|через {0} хвилини|через {0} хвилин|через {0} хвилини\n\
{0} годину тому|{0} години тому|{0} годин тому|{0} години тому\n\
через {0} годину|через {0} години|через {0} годин|через {0} години\n\
{0} день тому|{0} дні тому|{0} днів тому|{0} дня тому\n\
через {0} день|через {0} дні|через {0} днів|через {0} дня\n\
{0} тиждень тому|{0} тижні тому|{0} тижнів тому|{0} тижня тому\n\
через {0} тиждень|через {0} тижні|через {0} тижнів|через {0} тижня\n\
{0} місяць тому|{0} місяці тому|{0} місяців тому|{0} місяця тому\n\
через {0} місяць|через {0} місяці|через {0} місяців|через {0} місяця\n\
{0} рік тому|{0} роки тому|{0} років тому|{0} року тому\n\
через {0} рік|через {0} роки|через {0} років|через {0} року",
);

/// Urdu, `ur`.
pub static UR: Language = Language(
    "\
ur\n\
Arab\n\
PK\n\
0\n\
.\n\
,\n\
.|,\n\
\u{200e}-\n\
NaN\n\
3331\n\
0%\n\
¤0\n\
PHPPHP|PKRRs|THB฿|USD$\n\
one:i = 1 and v = 0\n\
جنوری|فروری|مارچ|اپریل|مئی|جون|جولائی|اگست|ستمبر|اکتوبر|نومبر|دسمبر\n\
\n\
جنوری|فروری|مارچ|اپریل|مئی|جون|جولائی|اگست|ستمبر|اکتوبر|نومبر|دسمبر\n\
\n\
پیر|منگل|بدھ|جمعرات|جمعہ|ہفتہ|اتوار\n\
\n\
پیر|منگل|بدھ|جمعرات|جمعہ|ہفتہ|اتوار\n\
پیر|منگل|بدھ|جمعرات|جمعہ|ہفتہ|اتوار\n\
AM|PM\n\
EEEE، d MMMM، y\n\
d MMMM، y\n\
d MMM، y\n\
d/M/yy\n\
MMMM y\n\
h\n\
h:mm a\n\
HH:mm\n\
{1} کو {0}|{1} کو {0}|{1}، {0}|{1}، {0}\n\
گزشتہ کل|آج|آئندہ کل\n\
اب\n\
گزشتہ ماہ|اگلا مہینہ\n\
گزشتہ سال|اگلے سال\n\
{0} سیکنڈ پہلے\n\
{0} سیکنڈ میں\n\
{0} منٹ پہلے\n\
{0} منٹ میں\n\
{0} گھنٹہ پہلے|{0} گھنٹے پہلے\n\
{0} گھنٹے میں\n\
{0} دن پہلے|{0} دنوں پہلے\n\
{0} دن میں|{0} دنوں میں\n\
{0} ہفتہ پہلے|{0} ہفتے پہلے\n\
{0} ہفتہ میں|{0} ہفتے میں\n\
{0} مہینہ پہلے|{0} مہینے پہلے\n\
{0} مہینہ میں|{0} مہینے میں\n\
{0} سال پہلے\n\
{0} سال میں",
);

/// Uzbek, `uz`.
pub static UZ: Language = Language(
    "\
uz\n\
Latn\n\
UZ\n\
0\n\
,\n\
\u{a0}\n\
,|\u{a0}\n\
-\n\
son\u{a0}emas\n\
3331\n\
0%\n\
0\u{a0}¤\n\
PHPPHP|UZSsoʻm\n\
one:n = 1\n\
yanvar|fevral|mart|aprel|may|iyun|iyul|avgust|sentabr|oktabr|noyabr|dekabr\n\
Yanvar|Fevral|Mart|Aprel|May|Iyun|Iyul|Avgust|Sentabr|Oktabr|Noyabr|Dekabr\n\
yan|fev|mar|apr|may|iyn|iyl|avg|sen|okt|noy|dek\n\
Yan|Fev|Mar|Apr|May|Iyn|Iyl|Avg|Sen|Okt|Noy|Dek\n\
dushanba|seshanba|chorshanba|payshanba|juma|shanba|yakshanba\n\
\n\
Dush|Sesh|Chor|Pay|Jum|Shan|Yak\n\
Du|Se|Ch|Pa|Ju|Sh|Ya\n\
TO|TK\n\
EEEE, d-MMMM, y\n\
d-MMMM, y\n\
d-MMM, y\n\
dd/MM/yy\n\
MMMM, y\n\
H\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1}, {0}|{1}, {0}|{1}, {0}|{1}, {0}\n\
kecha|bugun|ertaga\n\
hozir\n\
o‘tgan oy|keyingi oy\n\
o‘tgan yil|keyingi yil\n\
{0} soniya oldin\n\
{0} soniyadan keyin\n\
{0} daqiqa oldin\n\
{0} daqiqadan keyin\n\
{0} soat oldin\n\
{0} soatdan keyin\n\
{0} kun oldin\n\
{0} kundan keyin\n\
{0} hafta oldin\n\
{0} haftadan keyin\n\
{0} oy oldin\n\
{0} oydan keyin\n\
{0} yil oldin\n\
{0} yildan keyin",
);

/// Vietnamese, `vi`.
pub static VI: Language = Language(
    "\
vi\n\
Latn\n\
VN\n\
0\n\
,\n\
.\n\
,|.\n\
-\n\
NaN\n\
3331\n\
0%\n\
0\u{a0}¤\n\
AUDAU$|JPY¥|PHPPHP|THB฿\n\
\n\
tháng 1|tháng 2|tháng 3|tháng 4|tháng 5|tháng 6|tháng 7|tháng 8|tháng 9|tháng 10|tháng 11|tháng 12\n\
Tháng 1|Tháng 2|Tháng 3|Tháng 4|Tháng 5|Tháng 6|Tháng 7|Tháng 8|Tháng 9|Tháng 10|Tháng 11|Tháng 12\n\
thg 1|thg 2|thg 3|thg 4|thg 5|thg 6|thg 7|thg 8|thg 9|thg 10|thg 11|thg 12\n\
Tháng 1|Tháng 2|Tháng 3|Tháng 4|Tháng 5|Tháng 6|Tháng 7|Tháng 8|Tháng 9|Tháng 10|Tháng 11|Tháng 12\n\
Thứ Hai|Thứ Ba|Thứ Tư|Thứ Năm|Thứ Sáu|Thứ Bảy|Chủ Nhật\n\
\n\
Thứ 2|Thứ 3|Thứ 4|Thứ 5|Thứ 6|Thứ 7|CN\n\
T2|T3|T4|T5|T6|T7|CN\n\
SA|CH\n\
EEEE, d MMMM, y\n\
d MMMM, y\n\
d MMM, y\n\
d/M/yy\n\
MMMM 'năm' y\n\
H\n\
h:mm\u{202f}a\n\
HH:mm\n\
'lúc' {0} {1}|'lúc' {0} {1}|{0} {1}|{0} {1}\n\
Hôm qua|Hôm nay|Ngày mai\n\
bây giờ\n\
tháng trước|tháng sau\n\
năm ngoái|năm sau\n\
{0} giây trước\n\
sau {0} giây nữa\n\
{0} phút trước\n\
sau {0} phút nữa\n\
{0} giờ trước\n\
sau {0} giờ nữa\n\
{0} ngày trước\n\
sau {0} ngày nữa\n\
{0} tuần trước\n\
sau {0} tuần nữa\n\
{0} tháng trước\n\
sau {0} tháng nữa\n\
{0} năm trước\n\
sau {0} năm nữa",
);

/// Chinese, `zh`.
pub static ZH: Language = Language(
    "\
zh\n\
Hans\n\
CN\n\
0\n\
.\n\
,\n\
.|,\n\
-\n\
NaN\n\
3331\n\
0%\n\
¤0\n\
AUDAU$|CNY¥|ILRILS|PHPPHP\n\
\n\
一月|二月|三月|四月|五月|六月|七月|八月|九月|十月|十一月|十二月\n\
\n\
1月|2月|3月|4月|5月|6月|7月|8月|9月|10月|11月|12月\n\
\n\
星期一|星期二|星期三|星期四|星期五|星期六|星期日\n\
\n\
周一|周二|周三|周四|周五|周六|周日\n\
周一|周二|周三|周四|周五|周六|周日\n\
上午|下午\n\
y年M月d日EEEE\n\
y年M月d日\n\
y年M月d日\n\
y/M/d\n\
y年M月\n\
H\n\
ah:mm\n\
HH:mm\n\
{1} {0}|{1} {0}|{1} {0}|{1} {0}\n\
昨天|今天|明天\n\
现在\n\
上个月|下个月\n\
去年|明年\n\
{0}秒钟前\n\
{0}秒钟后\n\
{0}分钟前\n\
{0}分钟后\n\
{0}小时前\n\
{0}小时后\n\
{0}天前\n\
{0}天后\n\
{0}周前\n\
{0}周后\n\
{0}个月前\n\
{0}个月后\n\
{0}年前\n\
{0}年后",
);

/// Traditional Chinese, `zh-Hant`.
pub static ZH_HANT: Language = Language(
    "\
zh-Hant\n\
Hant\n\
TW\n\
0\n\
.\n\
,\n\
.|,\n\
-\n\
非數值\n\
3331\n\
0%\n\
¤0\n\
AUDAU$|JPY¥|KRW￦|PHPPHP|TWD$\n\
\n\
1月|2月|3月|4月|5月|6月|7月|8月|9月|10月|11月|12月\n\
\n\
1月|2月|3月|4月|5月|6月|7月|8月|9月|10月|11月|12月\n\
\n\
星期一|星期二|星期三|星期四|星期五|星期六|星期日\n\
\n\
週一|週二|週三|週四|週五|週六|週日\n\
一|二|三|四|五|六|日\n\
上午|下午\n\
y年M月d日 EEEE\n\
y年M月d日\n\
y年M月d日\n\
y/M/d\n\
y年M月\n\
h\n\
ah:mm\n\
HH:mm\n\
{1} {0}|{1} {0}|{1} {0}|{1}\u{2009}{0}\n\
昨天|今天|明天\n\
現在\n\
上個月|下個月\n\
去年|明年\n\
{0} 秒前\n\
{0} 秒後\n\
{0} 分鐘前\n\
{0} 分鐘後\n\
{0} 小時前\n\
{0} 小時後\n\
{0} 天前\n\
{0} 天後\n\
{0} 週前\n\
{0} 週後\n\
{0} 個月前\n\
{0} 個月後\n\
{0} 年前\n\
{0} 年後",
);

/// Traditional Chinese for Hong Kong, `zh-Hant-HK`.
pub static ZH_HANT_HK: Language = Language(
    "\
zh-Hant-HK\n\
Hant\n\
HK\n\
0\n\
.\n\
,\n\
.|,\n\
-\n\
非數值\n\
3331\n\
0%\n\
¤0\n\
AUDAU$|JPY¥|PHPPHP\n\
\n\
1月|2月|3月|4月|5月|6月|7月|8月|9月|10月|11月|12月\n\
\n\
1月|2月|3月|4月|5月|6月|7月|8月|9月|10月|11月|12月\n\
\n\
星期一|星期二|星期三|星期四|星期五|星期六|星期日\n\
\n\
週一|週二|週三|週四|週五|週六|週日\n\
一|二|三|四|五|六|日\n\
上午|下午\n\
y年M月d日EEEE\n\
y年M月d日\n\
y年M月d日\n\
d/M/y\n\
y年M月\n\
h\n\
ah:mm\n\
HH:mm\n\
{1} {0}|{1} {0}|{1} {0}|{1}\u{2009}{0}\n\
昨日|今日|明日\n\
現在\n\
上個月|下個月\n\
上年|下年\n\
{0} 秒前\n\
{0} 秒後\n\
{0} 分鐘前\n\
{0} 分鐘後\n\
{0} 小時前\n\
{0} 小時後\n\
{0} 日前\n\
{0} 日後\n\
{0} 星期前\n\
{0} 星期後\n\
{0} 個月前\n\
{0} 個月後\n\
{0} 年前\n\
{0} 年後",
);

/// Zulu, `zu`.
pub static ZU: Language = Language(
    "\
zu\n\
Latn\n\
ZA\n\
0\n\
.\n\
,\n\
.|,\n\
-\n\
NaN\n\
3331\n\
0%\n\
¤0\n\
PHPPHP|THB฿|USD$|ZARR\n\
one:i = 0 or n = 1\n\
Januwari|Februwari|Mashi|Ephreli|Meyi|Juni|Julayi|Agasti|Septhemba|Okthoba|Novemba|Disemba\n\
\n\
Jan|Feb|Mas|Eph|Mey|Jun|Jul|Aga|Sep|Okt|Nov|Dis\n\
\n\
UMsombuluko|ULwesibili|ULwesithathu|ULwesine|ULwesihlanu|UMgqibelo|ISonto\n\
\n\
Mso|Bil|Tha|Sin|Hla|Mgq|Son\n\
Mso|Bil|Tha|Sin|Hla|Mgq|Son\n\
AM|PM\n\
EEEE, MMMM d, y\n\
MMMM d, y\n\
MMM d, y\n\
M/d/yy\n\
MMMM y\n\
H\n\
h:mm\u{202f}a\n\
HH:mm\n\
{1} {0}|{1} {0}|{1} {0}|{1} {0}\n\
izolo|namhlanje|kusasa\n\
manje\n\
inyanga edlule|inyanga ezayo\n\
onyakeni odlule|unyaka ozayo\n\
{0} isekhondi eledlule|{0} amasekhondi edlule\n\
kusekhondi elingu-{0} elizayo|kumasekhondi angu-{0} ezayo\n\
{0} iminithi eledlule|{0} amaminithi edlule\n\
kuminithi elingu-{0} elizayo|kumaminithi angu-{0} ezayo\n\
{0} ihora eledlule|emahoreni angu-{0} edlule\n\
ehoreni elingu-{0} elizayo|emahoreni angu-{0} ezayo\n\
osukwini olungu-{0} olwedlule|ezinsukwini ezingu-{0} ezedlule.\n\
osukwini olungu-{0} oluzayo|ezinsukwini ezingu-{0} ezizayo\n\
evikini elingu-{0} eledlule|amaviki angu-{0} edlule\n\
evikini elingu-{0}|emavikini angu-{0}\n\
{0} inyanga edlule|{0} izinyanga ezedlule\n\
enyangeni engu-{0}|ezinyangeni ezingu-{0} ezizayo\n\
{0} unyaka odlule|{0} iminyaka edlule\n\
onyakeni ongu-{0} ozayo|eminyakeni engu-{0} ezayo",
);

/// Every language, for the tests.
#[cfg(test)]
pub(crate) static ALL: &[&Language] = &[
    &AF,
    &AM,
    &AR,
    &AR_EG,
    &AR_SA,
    &AZ,
    &BE,
    &BG,
    &BN,
    &BS,
    &CA,
    &CS,
    &CY,
    &DA,
    &DE,
    &DE_AT,
    &DE_CH,
    &EL,
    &EN,
    &EN_001,
    &EN_AU,
    &EN_CA,
    &EN_GB,
    &EN_IN,
    &ES,
    &ES_419,
    &ES_MX,
    &ET,
    &EU,
    &FA,
    &FI,
    &FIL,
    &FR,
    &FR_CA,
    &FR_CH,
    &GA,
    &GL,
    &GU,
    &HE,
    &HI,
    &HR,
    &HU,
    &HY,
    &ID,
    &IS,
    &IT,
    &IT_CH,
    &JA,
    &KA,
    &KK,
    &KM,
    &KN,
    &KO,
    &KY,
    &LO,
    &LT,
    &LV,
    &MK,
    &ML,
    &MN,
    &MR,
    &MS,
    &MY,
    &NB,
    &NE,
    &NL,
    &NL_BE,
    &NN,
    &PA,
    &PL,
    &PT,
    &PT_PT,
    &RO,
    &RU,
    &SK,
    &SL,
    &SQ,
    &SR,
    &SR_LATN,
    &SV,
    &SW,
    &TA,
    &TE,
    &TH,
    &TR,
    &UK,
    &UR,
    &UZ,
    &VI,
    &ZH,
    &ZH_HANT,
    &ZH_HANT_HK,
    &ZU,
];

/// The days that weeks start with, where it is not Monday, and the regions.
pub(crate) const FIRST_DAYS: [(u8, &str); 3] = [
    (4, "MV"),
    (5, "AF BH DJ DZ EG IQ IR JO KW LY OM QA SD SY"),
    (
        6,
        "AG AS BD BR BS BT BW BZ CA CO DM DO ET GT GU HK HN ID IL IN IS JM JP KE KH KR LA MH MM MO MT MX MZ NI NP PA PE PH PK PR PT PY SA SG SV TH TT TW UM US VE VI WS YE ZA ZW",
    ),
];

/// The symbols of currencies where a language has none of its own.
pub(crate) const CURRENCIES: &str = "\
AUDA$|BRLR$|CADCA$|CNYCN¥|EUR€|GBP£|HKDHK$|ILS₪|INR₹|JPYJP¥|KRW₩|MXNMX$|NZDNZ$|PHP₱|TWDNT$|USDUS$|VND₫|XAFFCFA|XCDEC$|XCGCg.|XOFF\u{202f}CFA|XPFCFPF";

/// The digits after the point of the currencies that have not two.
pub(crate) const CURRENCY_DIGITS: [(usize, &str); 3] = [
    (
        0,
        "ADP AFN ALL BIF BYR CLP COP DJF ESP GNF HUF IDR IQD IRR ISK ITL JPY KMF KPW KRW LAK LBP LUF MGA MGF MMK MRO PKR PYG RWF SLL SOS STD SYP TMM TRL UGX UYI VND VUV XAF XOF XPF YER ZMK ZWD",
    ),
    (3, "BHD JOD KWD LYD OMR TND"),
    (4, "CLF UYW"),
];
