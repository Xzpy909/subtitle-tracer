//! Small files of the XML formats, in the way of the other samples.

use super::Sample;
use subtitle_tracer::Format;

pub const TTML: &str = r##"<?xml version="1.0" encoding="UTF-8"?>
<tt xmlns="http://www.w3.org/ns/ttml" xmlns:ttp="http://www.w3.org/ns/ttml#parameter"
    xmlns:tts="http://www.w3.org/ns/ttml#styling" xmlns:itts="http://www.w3.org/ns/ttml/profile/imsc1#styling"
    ttp:frameRate="25" ttp:tickRate="1000" ttp:cellResolution="40 20" xml:lang="en">
  <head>
    <metadata><ttm:title>Moonforge</ttm:title></metadata>
    <styling>
      <style xml:id="base" tts:color="yellow" tts:fontSize="80%" tts:textAlign="center"/>
      <style xml:id="strong" style="base" tts:fontWeight="bold" tts:color="#ff000080"/>
    </styling>
    <layout>
      <region xml:id="low" tts:origin="10% 70%" tts:extent="80% 20%" tts:displayAlign="after"/>
      <region xml:id="high" tts:origin="10% 10%" tts:extent="80% 20%">
        <style tts:displayAlign="before"/>
        <style tts:padding="5% 10%"/>
      </region>
    </layout>
  </head>
  <body region="low" style="base">
    <div>
      <p begin="1s" end="3s">One
        <span style="strong">two</span> &amp; <br/> three</p>
      <p begin="00:00:02:00" dur="2s">four</p>
    </div>
    <div begin="10s">
      <p begin="500t" end="1500ms" region="high" tts:textAlign="end" itts:forcedDisplay="true">five</p>
      <p begin="50f" end="100f" timeContainer="seq">
        <span dur="1s">six</span> <span dur="1s">seven</span>
      </p>
      <p begin="5s" end="6s" tts:visibility="hidden">nothing<set begin="0.5s" tts:visibility="visible"/></p>
    </div>
  </body>
</tt>
"##;

pub const INTEROP: &str = r##"<?xml version="1.0" encoding="UTF-8"?>
<DCSubtitle Version="1.0">
  <SubtitleID>1</SubtitleID>
  <MovieTitle>Moonforge</MovieTitle>
  <Language>English</Language>
  <LoadFont Id="Font1" URI="calypso.ttf"/>
  <Font Id="Font1" Color="FFFFFF00" Size="42">
    <Subtitle SpotNumber="1" TimeIn="00:00:01:000" TimeOut="00:00:02:125" FadeUpTime="5">
      <Text VAlign="bottom" VPosition="14">One</Text>
      <Text VAlign="bottom" VPosition="8"><Font Italic="yes">two</Font> three</Text>
    </Subtitle>
    <Subtitle SpotNumber="2" TimeIn="00:00:03:000" TimeOut="00:00:04:000">
      <Text VAlign="top" VPosition="10" HAlign="left" HPosition="20">four</Text>
      <Text VAlign="bottom" VPosition="10">five</Text>
    </Subtitle>
  </Font>
</DCSubtitle>
"##;

pub const REEL: &str = r##"<?xml version="1.0" encoding="UTF-8"?>
<dcst:SubtitleReel xmlns:dcst="http://www.smpte-ra.org/schemas/428-7/2014/DCST">
  <dcst:EditRate>24 1</dcst:EditRate>
  <dcst:TimeCodeRate>24</dcst:TimeCodeRate>
  <dcst:StartTime>01:00:00:00</dcst:StartTime>
  <dcst:SubtitleList>
    <dcst:Font Size="39.6" Weight="bold">
      <dcst:Subtitle SpotNumber="7" TimeIn="01:00:01:12" TimeOut="01:00:02:06">
        <dcst:Text Valign="bottom" Vposition="10" Hposition="-10">One<dcst:Space/><dcst:Ruby><dcst:Rb>two</dcst:Rb><dcst:Rt>2</dcst:Rt></dcst:Ruby></dcst:Text>
      </dcst:Subtitle>
    </dcst:Font>
  </dcst:SubtitleList>
</dcst:SubtitleReel>
"##;

pub const USF: &str = r##"<?xml version="1.0" encoding="UTF-8"?>
<USFSubtitles version="1.0">
  <metadata><title>Moonforge</title><language code="eng">English</language></metadata>
  <styles>
    <style name="Song"><fontstyle italic="yes" color="#80FFFF00"/><position alignment="TopCenter"/></style>
    <style name="Default"><fontstyle face="Calypso Sans" size="24"/><position alignment="BottomCenter" vertical-margin="10%"/></style>
  </styles>
  <subtitles>
    <language code="eng">English</language>
    <subtitle start="00:00:01.000" stop="00:00:02.500">
      <text>One <b>two</b><br/>three</text>
    </subtitle>
    <subtitle start="3" duration="1.5">
      <text style="Song"><font color="#0000FF" size="+5">four</font></text>
      <karaoke>f<k t="100"/>ive</karaoke>
    </subtitle>
  </subtitles>
</USFSubtitles>
"##;

pub const ALL: [Sample; 4] = [
    (
        Format::Ttml,
        TTML,
        &[
            (1000, 2000, "One two &\nthree"),
            (2000, 3000, "One two &\nthree\nfour"),
            (3000, 4000, "four"),
            (10500, 11500, "five"),
            (12000, 13000, "six"),
            (13000, 14000, "seven"),
            (15500, 16000, "nothing"),
        ],
    ),
    (
        Format::DcSubtitle,
        INTEROP,
        &[
            (1000, 2500, "One\ntwo three"),
            (3000, 4000, "four"),
            (3000, 4000, "five"),
        ],
    ),
    (Format::DcSubtitle, REEL, &[(1500, 2250, "One two(2)")]),
    (
        Format::Usf,
        USF,
        &[
            (1000, 2500, "One two\nthree"),
            (3000, 4500, "four"),
            (3000, 4500, "five"),
        ],
    ),
];
