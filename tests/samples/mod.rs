//! A small file of each text format, and what it says: the start and end in
//! thousandths of a second, and the text. The video has 25 pictures per second.

use subtitle_tracer::Format;

#[allow(dead_code)]
pub mod xml;

pub type Sample = (Format, &'static str, &'static [(i64, i64, &'static str)]);

#[allow(dead_code)]
pub const ALL: [Sample; 15] = [
    (
        Format::MicroDvd,
        "{1}{1}25\n{DEFAULT}{}{C:$00FFFF}\n{25}{50}{y:i}{c:$0000FF}Moonforge|two\n\
         {50}{75}{Y:b}{P:0}{o:10,20}/three|four\n{100}{}open\n{125}{150}{unknown}\n",
        &[
            (1000, 2000, "Moonforge\ntwo"),
            (2000, 3000, "three\nfour"),
            (4000, 5000, "open"),
            (5000, 6000, "{unknown}"),
        ],
    ),
    (
        Format::SubViewer,
        "[INFORMATION]\n[TITLE]Moonforge\n[DELAY]0\n[END INFORMATION]\n[SUBTITLE]\n\
         [COLF]&H00FFFF,[STYLE]bd,[SIZE]18,[FONT]Calypso Sans\n\
         00:00:01.00,00:00:02.50\nOne[br]two\n\n00:00:03.00,00:00:04.00\nthree\nfour\n",
        &[(1000, 2500, "One\ntwo"), (3000, 4000, "three\nfour")],
    ),
    (
        Format::SubViewer,
        "[TITLE]\nMoonforge\n[DELAY]\n1\n[BEGIN]\n******** START SCRIPT ********\n\
         [00:00:01]\nOne|two\n[00:00:03]\n\n[00:00:04]\nthree\n[00:00:06]\n\n[END]\n",
        &[(2000, 4000, "One\ntwo"), (5000, 7000, "three")],
    ),
    (
        Format::Mpl2,
        "[10][25]/One|\\two|_three\n[30][45] four/five\n[50][]open\n[55][60]six\n",
        &[
            (1000, 2500, "One\ntwo\nthree"),
            (3000, 4500, "four/five"),
            (5000, 5500, "open"),
            (5500, 6000, "six"),
        ],
    ),
    (
        Format::TmPlayer,
        "00:00:01:One|two\n00:00:03=three\n00:00:03,2=four\n00:00:05:\n00:00:06:five\n",
        &[
            (1000, 3000, "One\ntwo"),
            (3000, 5000, "three\nfour"),
            (6000, 8333, "five"),
        ],
    ),
    (
        Format::VPlayer,
        "00:00:01.50:One|two\n00:00:03.25 three\n00:00:04.00:\n",
        &[(1500, 3250, "One\ntwo"), (3250, 4000, "three")],
    ),
    (
        Format::Sami,
        "<SAMI>\n<HEAD><STYLE TYPE=\"text/css\">\n<!--\nP { color: white; }\n\
         .ENCC { Name: English; lang: en-US; SAMIType: CC; }\n.DECC {lang:de-DE;}\n-->\n\
         </STYLE></HEAD>\n<BODY>\n<SYNC Start=1000><P Class=ENCC>One<br>\n  <b>two</b>\n  words\n\
         <SYNC Start=1000><P Class=DECC>Eins &amp;\nzwei\n\
         <SYNC Start=2500><P Class=ENCC>&nbsp;\n<SYNC Start=3000><P Class=DECC>&nbsp;\n\
         <SYNC Start=4000><P Class=ENCC>three\n<SYNC Start=5000><P Class=ENCC>&nbsp;\n\
         </BODY>\n</SAMI>\n",
        &[
            (1000, 2500, "One\ntwo words"),
            (1000, 3000, "Eins & zwei"),
            (4000, 5000, "three"),
        ],
    ),
    (
        Format::RealText,
        "<window type=\"generic\" duration=\"0:10.0\">\n<time begin=\"1\" end=\"0:02.5\"/>One<br/>\n\
         <b>two</b>\n<time begin=\"00:00:03.0\"/><clear/>three\n<time begin=\"4\" end=\"5\"/>four\n\
         </window>\n",
        &[
            (1000, 2500, "One\ntwo"),
            (3000, 4000, "three"),
            (4000, 5000, "four"),
        ],
    ),
    (
        Format::JacoSub,
        "#TIMERES 10\n#SHIFT 1.0\nMade by nobody\n0:00:01.0 0:00:02.5 VTJL {a {note}}One\\ntwo\n\
         0:00:03.0 0:00:04.0 D \\Bthree\\N \\\n   four~five\n@50 @60 JR six\n",
        &[
            (2000, 3500, "One\ntwo"),
            (4000, 5000, "three four\u{a0}five"),
            (6000, 7000, "six"),
        ],
    ),
    (
        Format::Pjs,
        "10,25,\"One|two\"\n   30,  45,\"three \"four\"\"\n",
        &[(1000, 2500, "One\ntwo"), (3000, 4500, "three \"four\"")],
    ),
    (
        Format::MpSub,
        "TITLE=Moonforge\nFORMAT=TIME\n\n1 1.5\nOne\ntwo\n\n0.5 1\nthree\n",
        &[(1000, 2500, "One\ntwo"), (3000, 4000, "three")],
    ),
    (
        Format::MpSub,
        "FORMAT=25\n\n25 50\nOne\n\n25 25\ntwo\n",
        &[(1000, 3000, "One"), (4000, 5000, "two")],
    ),
    (
        Format::AqTitle,
        "-->> 25\nOne\ntwo\n\n-->> 50\n\n\n-->> 100\nthree\n\n-->> 125\n\n",
        &[(1000, 2000, "One\ntwo"), (4000, 5000, "three")],
    ),
    (
        Format::SpruceStl,
        "//Moonforge\n$FontName = Calypso Sans\n$HorzAlign = Left\n$VertAlign = Top\n\
         00:00:01:05 , 00:00:02:10 , ^IOne^I|two\n$Bold = TRUE\n\
         00:00:03:00\t,\t00:00:04:20\t,\t2^3\n",
        &[(1200, 2400, "One\ntwo"), (3000, 4800, "2^3")],
    ),
    (
        Format::Lrc,
        "[ti:Moonforge]\n[offset:+500]\n[00:01.50][00:05.50]One\n[00:03.50]<00:03.50>two <00:04.00>words\n\
         [00:04.50]\n[00:07.00]\n",
        &[
            (1000, 3000, "One"),
            (3000, 4000, "two words"),
            (5000, 6500, "One"),
        ],
    ),
];
