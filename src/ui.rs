//! Panadapter ekranı (A · panelli düzen, QRP DDS renk dili).
//!
//! ```text
//!   0 ┌ üst şerit: QMXPan · durum · WiFi ───────────────────────────────┐
//!  32 │ büyük frekans          │ band kartı │ S-metre kartı              │
//! 114 │ mod çipleri · BW · SPAN                                          │
//! 148 │ spektrum paneli (dB ızgara, geçiş bandı, LO bölgesi, ayar etiketi)│
//! 290 │ frekans ölçeği                                                    │
//! 310 │ şelale                                                            │
//! 442 │ tuş çubuğu: BAND · ZOOM · DISPLAY · MEM · WIFI · MENU            │
//!     └───────────────────────────────────────────────────────────────────┘
//! ```
//! Yatay eksen 48 kHz: 800 piksel × 60 Hz. Ekranın ortası (x=400) QMX'in LO
//! frekansıdır; QMX'te LO, ayar frekansının 12 kHz altında durur, bu yüzden
//! ayar işareti x=600'dedir.

use crate::dsp::N;
use crate::fonts::*;
use crate::gfx::{self, blend, rrect, text, text_c, text_r, th};
use crate::lcd::{Framebuffer, W};
use crate::settings::Settings;

// --------------------------------------------------------------- yerleşim

pub const TOP_H: i32 = 30;
/// Üst şeritteki UTC saatinin yeri
const UTC_X: i32 = 236;
const FREQ_Y: i32 = 100;
const CARD_Y: i32 = 36;
const CARD_H: i32 = 72;
const BAND_X: i32 = 330;
const BAND_W: i32 = 96;
const SM_X: i32 = 434;
const SM_W: i32 = 358;
const CHIP_Y: i32 = 116;
const CHIP_H: i32 = 26;
const MODE_X: i32 = 12;
const MODE_W: i32 = 56;
const MODE_STEP: i32 = 62;

pub const SPEC_Y: usize = 148;
pub const SPEC_H: usize = 142;
pub const SCALE_Y: usize = SPEC_Y + SPEC_H;
pub const SCALE_H: usize = 20;
pub const WF_Y: usize = SCALE_Y + SCALE_H;
pub const WF_H: usize = 128;
const KEY_Y: i32 = 444;
const KEY_H: i32 = 30;

/// QMX'te LO, ayar frekansının bu kadar altında (CW dışındaki modlarda).
/// CW'de buna QMX'in "CW offset" değeri eklenir (varsayılan 700 Hz):
/// IF = 12000 + CW offset. Bkz. dsp::IF_HZ.
pub const LO_OFFSET: i64 = 12_000;
/// ×1'de LO'nun iki yanında örtülen bin (46.9 Hz/bin): yalnız DC'nin kendisi
const LO_GAP: usize = 1;
/// LO'nun gürültü eteğinin düzleştirildiği uzaklık (bin, ±1,1 kHz). Etek 17 m ve
/// yukarısında, bant gürültüsü düşük olduğu için belirgindir (`Ui::track_lo`)
const LO_SKIRT: usize = 24;
/// Eteğin karşılaştırıldığı gürültü: LO_SKIRT'in dışından buraya kadar
const LO_REF: usize = 40;
/// Bant değişince eteğin hızlı öğrenildiği kare sayısı (~3 sn)
const LO_FAST: u32 = 72;
/// Ekranın yarı genişliği (piksel)
pub const W_HALF: i64 = W as i64 / 2;

/// Yatay eksen: büyütmeye göre Hz/piksel, ayar çizgisinin yeri, LO bölgesi.
/// ×1: 48 kHz, ortada LO, ayar çizgisi LO + IF'te. Büyütmede ortada ayar frekansı.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct View {
    pub zoom: u32,
    /// Ayar frekansının LO'ya göre konumu (Hz): 12000, CW'de 12000 + CW offset
    pub if_hz: i64,
    /// Büyütmede ekran ortasının ayar frekansına uzaklığı (Hz). FT8/FT4 açıkken
    /// +1500: ayarın 0..3 kHz üstündeki dijital bant ortaya gelir. ×1'de etkisiz.
    pub ofs: i64,
}

// Not: hesaplar tam sayıyla (Hz/piksel = 60/zoom). f64 kullanan sürüm Xtensa
// LLVM'de "Cannot select: Constant<32000>" derleme hatası veriyordu.
impl View {
    /// `px` piksel kaç Hz (60/zoom Hz/piksel)
    pub fn px_to_hz(&self, px: i64) -> i64 {
        px * 60 / self.zoom as i64
    }
    /// `hz` kaç piksel (aşağı yuvarlanır)
    pub fn hz_to_px(&self, hz: i64) -> i64 {
        hz * self.zoom as i64 / 60
    }
    pub fn dial_x(&self) -> i32 {
        if self.zoom == 1 {
            (W as i64 / 2 + self.if_hz / 60) as i32
        } else {
            (W as i64 / 2 - self.hz_to_px(self.ofs)) as i32
        }
    }
    /// LO sızıntısının örtüldüğü "veri yok" bölgesi: ortanın iki yanında LO_GAP bin
    pub fn lo_region(&self) -> Option<(usize, usize)> {
        (self.zoom == 1).then_some(((N / 2 - LO_GAP) * W / N, (N / 2 + LO_GAP) * W / N))
    }
    /// Ekranın ortasındaki (x=400) frekans
    pub fn center(&self, dial: u64) -> i64 {
        if self.zoom == 1 {
            dial as i64 - self.if_hz
        } else {
            dial as i64 + self.ofs
        }
    }
    /// Büyütmede seyrelticinin 0 Hz'e indireceği frekans (LO'ya göre)
    pub fn zoom_center(&self) -> i64 {
        self.if_hz + self.ofs
    }
    pub fn x_to_freq(&self, x: i32, dial: u64) -> u64 {
        (self.center(dial) + self.px_to_hz(x as i64 - W as i64 / 2)).max(0) as u64
    }
    fn in_lo(&self, x: usize) -> bool {
        self.lo_region().is_some_and(|(a, b)| x >= a && x <= b)
    }
}

/// Üst şeritteki mod çipleri (QMX CAT kodları: MD1 LSB, MD2 USB, MD3 CW, MD6 DIGI,
/// MD5 AM — QMX yazılımı 1_04_001'den beri, deneysel ve yalnız alma)
pub const MODES: [&str; 5] = ["LSB", "USB", "CW", "DIGI", "AM"];
/// Mod çiplerinden sonraki BW / SPAN / MODE kutularının başladığı x
const INFO_X: i32 = MODE_X + MODES.len() as i32 * MODE_STEP + 8;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Key {
    Band,
    Cw,
    Ft8,
    Display,
    Zoom,
    Menu,
}
/// (tuş, yazı, etkin mi)
const KEYS: [(Key, &str, bool); 6] = [
    (Key::Band, "BAND", true),
    (Key::Cw, "CW", true),
    (Key::Ft8, "FT8", true),
    (Key::Display, "DISPLAY", true),
    (Key::Zoom, "ZOOM", true),
    (Key::Menu, "MENU", true),
];

/// Şelalenin altındaki CW metin paneli yüksekliği
const PANEL_H: usize = 52;

/// Spektrumda gösterilen istasyon etiketi (FT8 çözümleri)
#[derive(Clone, PartialEq, Debug)]
pub struct Label {
    /// Sinyalin RF frekansı (Hz)
    pub rf: u64,
    pub text: String,
    pub color: u16,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Panel {
    None,
    Cw,
    Ft8,
}

fn key_x(i: usize) -> i32 {
    8 + (i as i32 * 263) / 2
}

/// Tuş çubuğunda dokunulan (etkin) tuş
pub fn key_at(x: i32, y: i32) -> Option<Key> {
    if y < KEY_Y - 4 {
        return None;
    }
    (0..KEYS.len()).find_map(|i| {
        let x0 = key_x(i);
        (x >= x0 && x < x0 + 125 && KEYS[i].2).then_some(KEYS[i].0)
    })
}

/// Üst bölümde dokunulan nokta bir mod çipiyse onu döndürür.
pub fn mode_chip_at(x: i32, y: i32) -> Option<&'static str> {
    if !(CHIP_Y - 4..=CHIP_Y + CHIP_H + 4).contains(&y) {
        return None;
    }
    MODES.iter().enumerate().find_map(|(i, m)| {
        let x0 = MODE_X + i as i32 * MODE_STEP;
        (x >= x0 && x < x0 + MODE_W).then_some(*m)
    })
}

/// Frekans yazısına ya da band kartına dokunuldu mu (band penceresini açar)
pub fn freq_area_at(x: i32, y: i32) -> bool {
    (TOP_H..CHIP_Y - 4).contains(&y) && x < SM_X
}

/// Seçili modun alıcı penceresi, ayar frekansına göre Hz cinsinden (alt, üst).
/// Genişlik QMX'ten (FW) okunamazsa varsayılanlar: SSB/DIGI 2700, CW 300 Hz.
pub fn passband(mode: &str, width: Option<u32>) -> Option<(i64, i64)> {
    let w = |def: u32| width.filter(|&w| w > 0).unwrap_or(def) as i64;
    match mode {
        "USB" | "DIGI" => Some((0, w(2700))),
        "LSB" | "DIGI-R" => Some((-w(2700), 0)),
        "CW" | "CW-R" => Some((-w(300) / 2, w(300) / 2)),
        // QMX AM filtresi 150-3200 Hz (ses): taşıyıcının iki yanında 3.2 kHz
        "AM" => Some((-w(3200), w(3200))),
        "FM" => Some((-w(10000) / 2, w(10000) / 2)),
        _ => None,
    }
}

/// S birimi: S9 = -73 dBm, S birimi başına 6 dB (S1 = -121 dBm)
pub fn s_units(dbm: f32) -> String {
    if dbm > -73.0 {
        format!("S9+{:.0}", dbm + 73.0)
    } else {
        let s = (9.0 + (dbm + 73.0) / 6.0).floor().max(0.0);
        format!("S{s:.0}")
    }
}

pub fn fmt_freq(hz: u64) -> String {
    let mhz = hz / 1_000_000;
    let khz = (hz / 1000) % 1000;
    let h = hz % 1000;
    format!("{mhz}.{khz:03}.{h:03}")
}


// ---------------------------------------------------------------- paletler

type Stops = &'static [(f32, (f32, f32, f32))];
pub const PALETTES: [(&str, Stops); 3] = [
    // siyah → lacivert → mavi → camgöbeği → sarı → kırmızı → beyaz
    (
        "Classic",
        &[
            (0.00, (0.0, 0.0, 0.0)),
            (0.15, (0.0, 0.0, 0.35)),
            (0.35, (0.0, 0.25, 0.85)),
            (0.55, (0.0, 0.85, 0.85)),
            (0.72, (1.0, 0.95, 0.0)),
            (0.88, (1.0, 0.15, 0.0)),
            (1.00, (1.0, 1.0, 1.0)),
        ],
    ),
    ("Gray", &[(0.0, (0.0, 0.0, 0.0)), (1.0, (1.0, 1.0, 1.0))]),
    (
        "Amber",
        &[
            (0.00, (0.0, 0.0, 0.0)),
            (0.40, (0.35, 0.12, 0.0)),
            (0.75, (1.0, 0.6, 0.0)),
            (1.00, (1.0, 1.0, 0.7)),
        ],
    ),
];

fn palette(idx: usize) -> [u16; 256] {
    let stops = PALETTES[idx.min(PALETTES.len() - 1)].1;
    let mut p = [0u16; 256];
    for (i, out) in p.iter_mut().enumerate() {
        let t = i as f32 / 255.0;
        let k = stops
            .windows(2)
            .position(|w| t <= w[1].0)
            .unwrap_or(stops.len() - 2);
        let (t0, c0) = stops[k];
        let (t1, c1) = stops[k + 1];
        let f = ((t - t0) / (t1 - t0)).clamp(0.0, 1.0);
        let mix = |a: f32, b: f32| a + (b - a) * f;
        let (r, g, b) = (mix(c0.0, c1.0), mix(c0.1, c1.1), mix(c0.2, c1.2));
        let hex = ((r * 255.0) as u32) << 16 | ((g * 255.0) as u32) << 8 | (b * 255.0) as u32;
        *out = gfx::rgb(hex);
    }
    p
}

// ------------------------------------------------------------- üst bölüm

/// Üst bölümde gösterilen her şey; yalnızca değişen parça yeniden çizilir.
#[derive(Clone, PartialEq, Default)]
pub struct Hdr {
    pub dial: Option<u64>,
    pub mode: String,
    pub bw: Option<u32>,
    pub status: String,
    pub ok: bool,
    pub net: String,
    /// dBm, tam sayıya yuvarlanmış (1 dB değişimde yeniden çizilir)
    pub smeter: Option<i32>,
    pub zoom: u32,
    /// UTC saati "21:31:17" (saat ayarlı değilse boş)
    pub utc: String,
}

pub struct Ui {
    /// Her piksel sütunu için yumuşatılmış dB
    smooth: Vec<f32>,
    /// Gürültü tabanı (yavaşça izlenir)
    floor: f32,
    /// Spektrumun alt sınırı: 5 dB'ye yuvarlanmış, ızgara etiketleri buna göre
    bottom: f32,
    palette: [u16; 256],
    set: Settings,
    spectrum_hidden: bool,
    /// Şelalenin çizildiği ayar frekansı (yatay kaydırma için)
    wf_dial: Option<i64>,
    /// Yatay eksen (büyütme)
    view: View,
    /// Spektrumun üstündeki istasyon etiketleri
    labels: Vec<Label>,
    /// Çizilen etiketlerin ekran dikdörtgenleri ve RF frekansları
    label_hits: Vec<(i32, i32, i32, i32, u64)>,
    ft8_key: &'static str,
    wf_acc: Vec<f32>,
    wf_count: u32,
    // Kare başına geçici tamponlar (ana görev yığını küçük; burada tutulur)
    col: Vec<f32>,
    sorted: Vec<f32>,
    ty: Vec<usize>,
    seg: Vec<(usize, usize)>,
    pty: Vec<usize>,
    pseg: Vec<(usize, usize)>,
    full_redraw: bool,
    force: Vec<bool>,
    cursor: Option<usize>,
    /// Geçiş bandı piksel aralığı
    pb: Option<(usize, usize)>,
    // Spektrum katmanları (SPEC_H satır): zemin, zemin+dolgu karışımı, üst katman
    bg: Framebuffer,
    bgfill: Framebuffer,
    over: Framebuffer,
    /// Katmanların hangi durum için hazırlandığı
    layers_for: Option<(i32, Option<(usize, usize)>, i32)>,
    over_for: Option<u64>,
    last: Hdr,
    /// Şelalenin o anki yüksekliği (metin paneli açıksa kısalır)
    wf_h: usize,
    // CW ve FT8 panelleri için ekran dışı katmanlar
    cw_layer: Framebuffer,
    ft8_layer: Framebuffer,
    /// CAL ofseti (dB): ızgara etiketleri dBm gösterir
    pub cal: f32,
    /// LO'dan j bin uzaktaki ortalama seviye, hızlı öğrenme sayacı ve son ayar
    lo_avg: [f32; LO_REF + 1],
    lo_fast: u32,
    lo_dial: u64,
    t_spec_us: u64,
    t_wf_us: u64,
    wf_lines: u32,
}

impl Ui {
    pub fn new(fb: &mut Framebuffer) -> Self {
        fb.buf.fill(th::BG);
        let ui = Self {
            smooth: vec![-130.0; W],
            floor: -125.0,
            bottom: -135.0,
            palette: palette(0),
            set: Settings::default(),
            spectrum_hidden: false,
            wf_dial: None,
            view: View { zoom: 1, if_hz: LO_OFFSET, ofs: 0 },
            lo_avg: [f32::NAN; LO_REF + 1],
            lo_fast: LO_FAST,
            lo_dial: 0,
            labels: Vec::new(),
            label_hits: Vec::new(),
            ft8_key: "FT8",
            wf_acc: vec![f32::MIN; W],
            wf_count: 0,
            col: vec![0.0; W],
            sorted: vec![0.0; W],
            ty: vec![0; W],
            seg: vec![(0, 0); W],
            pty: vec![0; W],
            pseg: vec![(0, 0); W],
            full_redraw: true,
            force: vec![false; W],
            cursor: None,
            pb: None,
            bg: Framebuffer::layer(SPEC_H, th::SPEC_BG),
            bgfill: Framebuffer::layer(SPEC_H, th::SPEC_BG),
            over: Framebuffer::layer(SPEC_H, 0),
            layers_for: None,
            over_for: None,
            last: Hdr::default(),
            wf_h: WF_H,
            cw_layer: Framebuffer::layer(PANEL_H, th::BG),
            ft8_layer: Framebuffer::layer(WF_H, th::BG),
            cal: 0.0,
            t_spec_us: 0,
            t_wf_us: 0,
            wf_lines: 0,
        };
        gfx::fill(fb, 0, WF_Y as i32, W as i32, WF_H as i32, 0);
        ui.draw_keys(fb, &[]);
        ui.draw_topbar(fb, "", false, "");
        ui.draw_freq(fb, None);
        ui.draw_band_card(fb, None);
        ui.draw_smeter(fb, None);
        ui.draw_chips(fb, "", None, 1);
        ui
    }

    // ------------------------------------------------------------ üst bölüm

    pub fn header(&mut self, fb: &mut Framebuffer, h: &Hdr) {
        let old = core::mem::take(&mut self.last);
        if h.status != old.status || h.ok != old.ok || h.net != old.net {
            self.draw_topbar(fb, &h.status, h.ok, &h.net);
            self.draw_utc(fb, &h.utc);
        } else if h.utc != old.utc {
            self.draw_utc(fb, &h.utc);
        }
        if h.dial != old.dial {
            self.draw_freq(fb, h.dial);
            let band = |d: Option<u64>| d.map(|f| (crate::bands::band_of(f), crate::bands::segment(f)));
            if band(h.dial) != band(old.dial) {
                self.draw_band_card(fb, h.dial);
            }
        }
        if h.smeter != old.smeter {
            self.draw_smeter(fb, h.smeter);
        }
        if h.mode != old.mode || h.bw != old.bw || h.zoom != old.zoom {
            self.draw_chips(fb, &h.mode, h.bw, h.zoom);
        }
        self.last = h.clone();
    }

    fn draw_topbar(&self, fb: &mut Framebuffer, status: &str, ok: bool, net: &str) {
        gfx::fill(fb, 0, 0, W as i32, TOP_H, th::PN);
        let x = text(fb, &F_B16, 12, 21, "QMXPan", th::CY);
        text(fb, &F_B14, x + 12, 20, "PANADAPTER", th::TX);
        // Durum: renkli nokta + yazı, ağ bilgisi en sağda
        let nw = gfx::text_w(&F_R14, net);
        let net_x = W as i32 - 12 - nw;
        if !net.is_empty() {
            text(fb, &F_R14, net_x, 20, net, th::MU);
        }
        let sw = gfx::text_w(&F_B14, status);
        let sx = net_x - 22 - sw;
        let dot = if ok { th::GR } else { th::AM };
        rrect(fb, sx - 13, 11, 8, 8, 4, dot);
        text(fb, &F_B14, sx, 20, status, th::TX);
    }

    /// Üst şeritte, başlığın sağında UTC saati
    fn draw_utc(&self, fb: &mut Framebuffer, utc: &str) {
        gfx::fill(fb, UTC_X, 0, 128, TOP_H, th::PN);
        let x = text(fb, &F_B12, UTC_X, 20, "UTC", th::MU);
        if utc.is_empty() {
            // Saat bilinmiyor: dokununca istasyon penceresinden kurulur
            text(fb, &F_B14, x + 6, 20, "set clock", th::MU);
        } else {
            text(fb, &F_B16, x + 6, 21, utc, th::AM);
        }
    }

    fn draw_freq(&self, fb: &mut Framebuffer, dial: Option<u64>) {
        gfx::fill(fb, 0, TOP_H, BAND_X - 4, CHIP_Y - 4 - TOP_H, th::BG);
        text(fb, &F_B12, 14, 50, "VFO A · CAT", th::MU);
        match dial {
            Some(f) => {
                let s = fmt_freq(f);
                let (main, tail) = s.split_at(s.len() - 4);
                let x = text(fb, &F_D56, 12, FREQ_Y, main, th::TX);
                let x = text(fb, &F_D36, x, FREQ_Y, tail, th::TX);
                text(fb, &F_B14, x + 6, FREQ_Y, "MHz", th::MU);
            }
            None => {
                text(fb, &F_B16, 14, 84, "Waiting for QMX...", th::AM);
            }
        }
    }

    fn draw_band_card(&self, fb: &mut Framebuffer, dial: Option<u64>) {
        gfx::fill(fb, BAND_X, CARD_Y, BAND_W, CARD_H, th::BG);
        rrect(fb, BAND_X, CARD_Y, BAND_W, CARD_H, 8, th::PN);
        let cx = BAND_X + BAND_W / 2;
        match dial.and_then(|f| crate::bands::band_of(f).map(|i| (i, f))) {
            Some((i, f)) => {
                text_c(fb, &F_B30, cx, CARD_Y + 38, &format!("{}m", crate::bands::BANDS[i].name), th::AM);
                text_c(fb, &F_B12, cx, CARD_Y + 60, crate::bands::segment(f), th::GR);
            }
            None => {
                text_c(fb, &F_B30, cx, CARD_Y + 38, "—", th::MU);
                let sub = if dial.is_some() { "out of band" } else { "" };
                text_c(fb, &F_B12, cx, CARD_Y + 60, sub, th::RD);
            }
        }
    }

    fn draw_smeter(&self, fb: &mut Framebuffer, dbm: Option<i32>) {
        gfx::fill(fb, SM_X, CARD_Y, SM_W, CARD_H, th::BG);
        rrect(fb, SM_X, CARD_Y, SM_W, CARD_H, 8, th::PN);
        text(fb, &F_B12, SM_X + 14, CARD_Y + 18, "SIGNAL", th::MU);
        // 22 bölme × 4 dB: S1 (-121 dBm) … S9 (-73) … S9+40 (-33)
        let n = 22;
        let bx = SM_X + 150;
        let bw = SM_W - 164;
        let lit = dbm.map_or(0, |d| ((d + 121 + 4) / 4).clamp(0, n));
        for i in 0..n {
            let x0 = bx + i * bw / n;
            let x1 = bx + (i + 1) * bw / n - 2;
            let c = if i < lit {
                if i < 12 { th::GR } else { th::RD }
            } else {
                th::LN
            };
            rrect(fb, x0, CARD_Y + 30, x1 - x0, 14, 2, c);
        }
        for (i, l) in [(0, "1"), (3, "3"), (6, "5"), (9, "7"), (12, "9"), (17, "+20"), (21, "+40")] {
            let cx = bx + i * bw / n + bw / n / 2 - 1;
            text_c(fb, &F_R11, cx, CARD_Y + 60, l, th::MU);
        }
        match dbm {
            Some(d) => {
                let x = text(fb, &F_B30, SM_X + 14, CARD_Y + 56, &s_units(d as f32), th::TX);
                text(fb, &F_R14, x.max(SM_X + 60) + 8, CARD_Y + 56, &format!("{}{} dBm", if d < 0 { "−" } else { "" }, d.abs()), th::MU);
            }
            None => {
                text(fb, &F_B30, SM_X + 14, CARD_Y + 56, "—", th::MU);
            }
        }
    }

    fn draw_chips(&self, fb: &mut Framebuffer, mode: &str, bw: Option<u32>, zoom: u32) {
        gfx::fill(fb, 0, CHIP_Y - 2, W as i32, CHIP_H + 4, th::BG);
        for (i, m) in MODES.iter().enumerate() {
            let x = MODE_X + i as i32 * MODE_STEP;
            let sel = *m == mode;
            rrect(fb, x, CHIP_Y, MODE_W, CHIP_H, 13, if sel { th::CY } else { th::PN2 });
            text_c(fb, &F_B14, x + MODE_W / 2, CHIP_Y + 18, m, if sel { th::ON_CY } else { th::TX });
        }
        let chip = |fb: &mut Framebuffer, x: i32, w: i32, l: &str, v: &str, c: u16| {
            rrect(fb, x, CHIP_Y, w, CHIP_H, 13, th::PN);
            text(fb, &F_B12, x + 12, CHIP_Y + 17, l, th::MU);
            text_r(fb, &F_B14, x + w - 12, CHIP_Y + 18, v, c);
        };
        let bwv = passband(mode, bw).map(|(a, b)| b - a);
        let bws = match bwv {
            Some(v) if v >= 1000 => format!("{:.1} kHz", v as f32 / 1000.0),
            Some(v) => format!("{v} Hz"),
            None => "—".into(),
        };
        chip(fb, INFO_X, 112, "BW", &bws, th::CY);
        chip(fb, INFO_X + 120, 112, "SPAN", &format!("{} kHz", 48 / zoom.max(1)), if zoom > 1 { th::CY } else { th::TX });
        if !MODES.contains(&mode) && !mode.is_empty() {
            chip(fb, INFO_X + 240, 112, "MODE", mode, th::AM);
        }
    }

    /// Tuş çubuğu; `active` içindeki tuşlar camgöbeği (açık) gösterilir.
    pub fn draw_keys(&self, fb: &mut Framebuffer, active: &[Key]) {
        gfx::fill(fb, 0, KEY_Y - 4, W as i32, 480 - KEY_Y + 4, th::BG);
        for (i, (k, label, enabled)) in KEYS.iter().enumerate() {
            let x = key_x(i);
            let on = active.contains(k);
            let (bg, fg) = match (enabled, on) {
                (true, true) => (th::CY, th::ON_CY),
                (true, false) => (th::PN2, th::TX),
                _ => (th::PN, th::LN),
            };
            rrect(fb, x, KEY_Y, 125, KEY_H, 7, bg);
            let zl;
            let label = if *k == Key::Zoom && self.view.zoom > 1 {
                zl = format!("ZOOM x{}", self.view.zoom);
                zl.as_str()
            } else if *k == Key::Ft8 {
                self.ft8_key
            } else {
                label
            };
            text_c(fb, &F_B14, x + 62, KEY_Y + 20, label, fg);
        }
    }

    /// Şelale alanındaki paneli seçer: CW metni şelalenin altında küçük bir
    /// şerittir; FT8 listesi şelalenin yerini tamamen alır.
    pub fn set_panel(&mut self, fb: &mut Framebuffer, p: Panel) {
        let h = match p {
            Panel::None => WF_H,
            Panel::Cw => WF_H - PANEL_H,
            Panel::Ft8 => 0,
        };
        if h != self.wf_h {
            self.wf_h = h;
            gfx::fill(fb, 0, WF_Y as i32, W as i32, WF_H as i32, if h == WF_H { 0 } else { th::BG });
            if h > 0 {
                gfx::fill(fb, 0, WF_Y as i32, W as i32, h as i32, 0);
            }
            self.wf_dial = None;
        }
    }

    /// FT8 listesi: başlık satırı ve en yeni mesajlar (en yeni üstte)
    pub fn draw_ft8_panel(&mut self, out: &mut Framebuffer, msgs: &[crate::ft8::Msg], st: &crate::ft8::Status, mycall: &str) {
        // Ekran dışı katmanda hazırlanır, tek seferde kopyalanır (titreme olmasın)
        let fb = &mut self.ft8_layer;
        let y0 = 0;
        let h = WF_H as i32;
        gfx::fill(fb, 0, y0, W as i32, h, th::BG);
        rrect(fb, 4, y0 + 2, W as i32 - 8, h - 4, 8, th::PN);
        rrect(fb, 12, y0 + 6, 40, 16, 8, th::AM);
        text_c(fb, &F_B12, 32, y0 + 18, "FT8", th::ON_AM);
        let head = if !st.time_ok {
            if crate::shared::ONLINE {
                "waiting for UTC time (WiFi) - or tap UTC at the top to set the clock".to_string()
            } else {
                "clock not set - tap UTC at the top to set it".to_string()
            }
        } else if st.last_slot.is_empty() {
            "listening - first decode after the next 15 s slot".to_string()
        } else {
            format!(
                "last slot {}:{}:{} UTC · {} decodes · {} ms",
                &st.last_slot[0..2.min(st.last_slot.len())],
                st.last_slot.get(2..4).unwrap_or(""),
                st.last_slot.get(4..6).unwrap_or(""),
                st.count,
                st.decode_ms
            )
        };
        text(fb, &F_R11, 62, y0 + 18, &head, th::MU);
        // Sütun başlıkları
        let cols = [(14, "UTC"), (78, "dB"), (118, "DT"), (162, "Hz"), (214, "Message")];
        let hy = y0 + 34;
        for (x, l) in cols {
            text(fb, &F_B12, x, hy, l, th::LN);
        }
        let row_h = 16;
        for (i, m) in msgs.iter().take(5).enumerate() {
            let y = hy + 17 + i as i32 * row_h;
            let fresh = m.slot == st.last_slot;
            let base = if fresh { th::TX } else { th::MU };
            let msg_c = if !mycall.is_empty() && m.text.contains(mycall) {
                th::AM
            } else if m.text.starts_with("CQ ") {
                th::GR
            } else {
                base
            };
            text(fb, &F_R14, 14, y, &m.slot, base);
            text_r(fb, &F_R14, 100, y, &format!("{:+}", m.snr), base);
            text_r(fb, &F_R14, 146, y, &format!("{:.1}", m.dt), base);
            text_r(fb, &F_R14, 200, y, &format!("{:.0}", m.freq), base);
            text(fb, &F_B14, 214, y, &m.text, msg_c);
        }
        blit(out, &self.ft8_layer, WF_Y);
    }

    /// CW paneli: durum satırı ve çözülen metnin son kısmı (sağdan akar).
    pub fn draw_cw_panel(&mut self, out: &mut Framebuffer, txt: &str, st: &crate::cw::Stat, dial: Option<u64>) {
        // Ekran dışı katmanda hazırlanır, tek seferde kopyalanır (titreme olmasın)
        let fb = &mut self.cw_layer;
        let y = 2;
        let h = PANEL_H as i32 - 4;
        gfx::fill(fb, 0, y - 2, W as i32, h + 4, th::BG);
        rrect(fb, 4, y, W as i32 - 8, h, 8, th::PN);
        // Sol: CW rozeti, ton ışığı ve hız
        rrect(fb, 12, y + 7, 38, 18, 9, th::CY);
        text_c(fb, &F_B12, 31, y + 20, "CW", th::ON_CY);
        rrect(fb, 58, y + 11, 10, 10, 5, if st.key { th::GR } else { th::LN });
        let info = if st.wpm > 0 {
            let rx = dial.map(|d| d as i64 + st.tone_hz as i64 - 700);
            match rx {
                Some(f) => format!("{} WPM · {} dB · {}", st.wpm, st.snr_db, fmt_freq(f as u64)),
                None => format!("{} WPM · {} dB", st.wpm, st.snr_db),
            }
        } else {
            "listening...".to_string()
        };
        text(fb, &F_R11, 12, y + 41, &info, th::MU);
        // Metin: son kısmı, en fazla panel genişliği kadar
        let maxw = W as i32 - 8 - 260;
        let mut start = txt.len();
        for (i, _) in txt.char_indices().rev() {
            if gfx::text_w(&F_B16, &txt[i..]) > maxw {
                break;
            }
            start = i;
        }
        text_r(fb, &F_B16, W as i32 - 18, y + 30, &txt[start..], th::TX);
        blit(out, &self.cw_layer, WF_Y + WF_H - PANEL_H);
    }

    // ------------------------------------------------------------- ölçek

    /// Frekans ölçeği: etiket aralığı büyütmeye göre (×1: 5 kHz … ×8: 500 Hz)
    pub fn scale(&self, fb: &mut Framebuffer, dial: Option<u64>) {
        gfx::fill(fb, 0, SCALE_Y as i32, W as i32, SCALE_H as i32, th::BG);
        let Some(dial) = dial else { return };
        let v = self.view;
        let (major, minor): (i64, i64) = match v.zoom {
            1 => (5000, 1000),
            2 => (2000, 500),
            4 => (1000, 200),
            _ => (500, 100),
        };
        let left = v.center(dial) - v.px_to_hz(W as i64 / 2);
        let right = left + v.px_to_hz(W as i64);
        let mut f = (left / minor + 1) * minor;
        while f < right {
            let x = v.hz_to_px(f - left) as i32;
            let is_major = f % major == 0;
            gfx::fill(fb, x, SCALE_Y as i32, 1, if is_major { 5 } else { 3 }, th::MU);
            if is_major {
                let s = if major >= 1000 {
                    format!("{}.{:03}", f / 1_000_000, (f / 1000) % 1000)
                } else {
                    format!("{}.{:03}.{}", f / 1_000_000, (f / 1000) % 1000, (f % 1000) / 100)
                };
                text_c(fb, &F_R11, x, SCALE_Y as i32 + 17, &s, th::MU);
            }
            f += minor;
        }
        // Ayar işareti: kehribar üçgen
        let dx = v.dial_x();
        for dy in 0..6 {
            gfx::fill(fb, dx - 5 + dy, SCALE_Y as i32 + dy, 11 - 2 * dy, 1, th::AM);
        }
    }

    pub fn view(&self) -> View {
        self.view
    }

    /// Ekranda (x, y) noktasındaki etiketin RF frekansı (dokunarak tam ayar için)
    pub fn label_at(&self, x: i32, y: i32) -> Option<u64> {
        self.label_hits
            .iter()
            .find(|(x0, y0, x1, y1, _)| x >= *x0 - 3 && x < *x1 + 3 && y >= *y0 - 3 && y < *y1 + 3)
            .map(|h| h.4)
    }

    /// FT8 tuşunun yazısı ("FT8", "FT8 LIST", "FT8 WF")
    pub fn set_ft8_key(&mut self, s: &'static str) {
        self.ft8_key = s;
    }

    /// İstasyon etiketlerini değiştirir (üst katman yeniden kurulur).
    pub fn set_labels(&mut self, labels: Vec<Label>) {
        if labels != self.labels {
            self.labels = labels;
            self.over_for = None;
            self.full_redraw = true;
        }
    }

    /// Büyütmeyi değiştirir: eksen, katmanlar ve şelale baştan kurulur.
    pub fn set_zoom(&mut self, fb: &mut Framebuffer, zoom: u32) {
        if zoom == self.view.zoom {
            return;
        }
        self.set_view(fb, View { zoom, ..self.view });
    }

    /// Ayar frekansının LO'ya göre konumunu değiştirir (CW'ye geçince / CW offset).
    pub fn set_if(&mut self, fb: &mut Framebuffer, if_hz: i64) {
        if if_hz == self.view.if_hz {
            return;
        }
        self.set_view(fb, View { if_hz, ..self.view });
    }

    /// Büyütmede ekran ortasının ayar frekansına uzaklığı (FT8/FT4 için +1500 Hz)
    pub fn set_ofs(&mut self, fb: &mut Framebuffer, ofs: i64) {
        if ofs == self.view.ofs {
            return;
        }
        self.set_view(fb, View { ofs, ..self.view });
    }

    fn set_view(&mut self, fb: &mut Framebuffer, v: View) {
        self.view = v;
        self.layers_for = None;
        self.over_for = None;
        self.full_redraw = true;
        self.smooth.fill(-130.0);
        self.clear_waterfall(fb);
    }

    // --------------------------------------------------- ayarlar ve durum

    pub fn redraw_all(&mut self) {
        self.full_redraw = true;
    }

    /// Başka bir sayfa açılırken: şelale alanına artık çizim yapılmasın
    /// (görünüm değişse bile clear_waterfall o sayfayı bozmasın).
    pub fn suspend(&mut self) {
        self.wf_h = 0;
    }

    /// Başka bir sayfadan dönünce panadapter ekranını baştan kurar
    /// (tuşlar ve şelale paneli çağıran tarafta).
    pub fn repaint(&mut self, fb: &mut Framebuffer) {
        fb.buf.fill(th::BG);
        self.last = Hdr::default();
        self.draw_topbar(fb, "", false, "");
        self.draw_freq(fb, None);
        self.draw_band_card(fb, None);
        self.draw_smeter(fb, None);
        self.draw_chips(fb, "", None, self.view.zoom);
        self.last.zoom = self.view.zoom;
        self.full_redraw = true;
        self.over_for = None;
        self.wf_h = usize::MAX;
    }

    /// S-metre kalibrasyonu değişince ızgara etiketleri (dBm) yeniden üretilir.
    pub fn set_cal(&mut self, cal: f32) {
        if cal != self.cal {
            self.cal = cal;
            self.layers_for = None;
        }
    }

    pub fn settings(&self) -> Settings {
        self.set
    }

    pub fn apply_settings(&mut self, s: Settings) {
        if s.palette != self.set.palette {
            self.palette = palette(s.palette as usize);
        }
        if s.spec_range != self.set.spec_range {
            self.full_redraw = true;
            self.layers_for = None;
        }
        self.set = s;
    }

    pub fn set_spectrum_hidden(&mut self, hidden: bool) {
        self.spectrum_hidden = hidden;
        if !hidden {
            self.full_redraw = true;
        }
    }

    /// Şelaleyi tamamen siler (band değişince eski bandın izleri kalmasın).
    pub fn clear_waterfall(&mut self, fb: &mut Framebuffer) {
        fb.buf[WF_Y * W..(WF_Y + self.wf_h) * W].fill(0);
        self.wf_dial = None;
    }

    pub fn set_cursor(&mut self, x: Option<usize>) {
        if x == self.cursor {
            return;
        }
        for c in [self.cursor, x].into_iter().flatten() {
            if c < W {
                self.force[c] = true;
            }
        }
        self.cursor = x.filter(|&c| c < W);
    }

    /// Geçiş bandını ayar frekansına göre Hz cinsinden ayarlar.
    pub fn set_passband(&mut self, pb: Option<(i64, i64)>) {
        let v = self.view;
        let px = pb.map(|(a, b)| {
            let to_x = |h: i64| (v.dial_x() as i64 + v.hz_to_px(h)).clamp(0, W as i64 - 1) as usize;
            (to_x(a), to_x(b))
        });
        if px != self.pb {
            self.pb = px;
        }
    }

    pub fn take_timing(&mut self) -> (f32, f32, u32) {
        let r = (
            self.t_spec_us as f32 / 1000.0,
            self.t_wf_us as f32 / 1000.0,
            self.wf_lines,
        );
        self.t_spec_us = 0;
        self.t_wf_us = 0;
        self.wf_lines = 0;
        r
    }

    // --------------------------------------------------- spektrum katmanları

    /// Zemin katmanı: panel, dB ızgarası ve etiketleri, geçiş bandı, LO bölgesi.
    /// Dolgu katmanı: aynısının üstüne %14 camgöbeği.
    // Xtensa LLVM 'Cannot select: Constant' hatasından kaçınmak için satır içine alınmaz
    #[inline(never)]
    fn build_layers(&mut self) {
        let grid_rows = self.grid_rows();
        let bg = &mut self.bg;
        bg.buf.fill(th::BG);
        rrect(bg, 0, 0, W as i32, SPEC_H as i32, 8, th::SPEC_BG);
        // Geçiş bandı: %13 kehribar
        if let Some((p0, p1)) = self.pb {
            for y in 0..SPEC_H {
                for x in p0..=p1 {
                    let i = y * W + x;
                    bg.buf[i] = blend(bg.buf[i], th::AM, 34);
                }
            }
        }
        // LO bölgesi (yalnız ×1'de görünür): ince koyu çizgi
        let v = self.view;
        if let Some((l0, l1)) = v.lo_region() {
            for y in 0..SPEC_H {
                for x in l0..=l1 {
                    bg.buf[y * W + x] = th::LO_BG;
                }
            }
        }
        // 10 dB'de bir ızgara çizgisi (etiketleri üst katmanda, iz üstlerini örtmesin)
        for y in grid_rows {
            for x in 0..W {
                if !v.in_lo(x) {
                    let i = y * W + x;
                    bg.buf[i] = blend(bg.buf[i], th::LN, 200);
                }
            }
        }
        // Geçiş bandı kenarları
        if let Some((p0, p1)) = self.pb {
            for y in 0..SPEC_H {
                for x in [p0, p1] {
                    let i = y * W + x;
                    bg.buf[i] = blend(bg.buf[i], th::AM, 140);
                }
            }
        }
        for i in 0..W * SPEC_H {
            self.bgfill.buf[i] = blend(self.bg.buf[i], th::CY, 36);
        }
    }

    /// Izgara çizgilerinin katman içindeki satırları ve dB değerleri (10 dB'de bir)
    fn grid(&self) -> Vec<(usize, f32)> {
        let bottom = self.bottom;
        let range = self.set.spec_range as f32;
        // draw_spectrum'daki to_y ile aynı ölçek (katman koordinatı)
        let to_y = |v: f32| (SPEC_H - 3) as f32 - (v - bottom) / range * (SPEC_H - 8) as f32;
        let mut out = Vec::new();
        let mut g = (bottom / 10.0).ceil() * 10.0;
        while g < bottom + range {
            let y = to_y(g).round();
            if y >= 6.0 && y < (SPEC_H - 2) as f32 {
                out.push((y as usize, g));
            }
            g += 10.0;
        }
        out
    }

    fn grid_rows(&self) -> Vec<usize> {
        self.grid().into_iter().map(|(y, _)| y).collect()
    }

    /// Üst katman: dBm etiketleri (koyu zeminli), ayar frekansında kesikli
    /// kehribar çizgi ve frekans etiketi. İzin üstünde kalır.
    // Xtensa LLVM 'Cannot select: Constant' hatasından kaçınmak için satır içine alınmaz
    #[inline(never)]
    fn build_overlay(&mut self, dial: Option<u64>) {
        // Eski etiketin kapladığı sütunlar yeniden çizilsin
        let dxu = self.view.dial_x() as usize;
        for x in dxu - 45..=(dxu + 45).min(W - 1) {
            self.force[x] = true;
        }
        let grid = self.grid();
        let cal = self.cal;
        let o = &mut self.over;
        o.buf.fill(0);
        for (y, g) in grid {
            let dbm = (g + cal).round() as i32;
            let s = format!("{}{}", if dbm < 0 { "−" } else { "" }, dbm.abs());
            let w = gfx::text_w(&F_R11, &s) + 8;
            let yy = y as i32;
            gfx::fill(o, 2, yy - 7, w, 13, th::SPEC_BG);
            rrect(o, 2, yy - 7, w, 13, 4, th::PN);
            text(o, &F_R11, 6, yy + 4, &s, th::MU);
        }
        let dx = self.view.dial_x();
        // Kesikli çizgi. Adım black_box ile gizlenir: LLVM'in Xtensa arka ucu bu
        // döngüden türettiği 40·W = 32000 sabitini seçemeyip derlemeyi kesiyordu.
        let stride = core::hint::black_box(W);
        let mut i = 20 * stride + dx as usize;
        for y in 20..SPEC_H {
            if y % 7 < 4 {
                o.buf[i] = th::AM;
            }
            i += stride;
        }
        // İstasyon etiketleri: frekans sırasıyla, çakışmayacak şekilde 3 satıra
        if let Some(d) = dial {
            let v = self.view;
            let mut placed: Vec<(i32, &Label)> = self
                .labels
                .iter()
                .map(|l| (dx + v.hz_to_px(l.rf as i64 - d as i64) as i32, l))
                .filter(|(x, _)| (40..W as i32 - 10).contains(x))
                .collect();
            placed.sort_by_key(|(x, _)| *x);
            let mut row_end = [i32::MIN; 3];
            let mut hits = Vec::new();
            for (x, l) in placed {
                let w = gfx::text_w(&F_R11, &l.text) + 8;
                let x0 = (x - w / 2).clamp(38, W as i32 - w - 2);
                if let Some(r) = (0..3).find(|&r| row_end[r] + 3 < x0) {
                    row_end[r] = x0 + w;
                    let y = 22 + r as i32 * 15;
                    hits.push((x0, SPEC_Y as i32 + y, x0 + w, SPEC_Y as i32 + y + 13, l.rf));
                    gfx::fill(o, x0, y, w, 13, th::SPEC_BG);
                    rrect(o, x0, y, w, 13, 4, th::PN2);
                    text(o, &F_R11, x0 + 4, y + 10, &l.text, l.color);
                    // Etiketten sinyale ince çizgi (adım black_box: Xtensa LLVM hatası)
                    let stride = core::hint::black_box(W);
                    let mut i = (y as usize + 13) * stride + x.clamp(0, W as i32 - 1) as usize;
                    for _ in 0..4 {
                        o.buf[i] = l.color;
                        i += stride;
                    }
                }
            }
            self.label_hits = hits;
        } else {
            self.label_hits.clear();
        }
        if let Some(d) = dial {
            let s = fmt_freq(d);
            let w = gfx::text_w(&F_B12, &s) + 14;
            // Ayar çizgisi kenara yakınsa (FT8 görünümünde sol kenarda) etiket
            // ekranın içinde kalsın
            let x0 = (dx - w / 2).clamp(2, W as i32 - w - 2);
            // Etiket önce spektrum zemin rengine boyanır ki yuvarlak köşelerin
            // yumuşatması siyaha (saydam) değil zemine karışsın
            gfx::fill(o, x0, 3, w, 15, th::SPEC_BG);
            rrect(o, x0, 3, w, 15, 7, th::AM);
            text_c(o, &F_B12, x0 + w / 2, 15, &s, th::ON_AM);
        }
    }

    // ------------------------------------------------------------- kare

    /// LO'nun iki yanındaki gürültü eteğini izler ve kareden çıkarır; böylece
    /// ortada geniş bir boşluk gerekmez. Etek iki yanda birden görülür: 2 bin'den
    /// uzakta iki yanın zayıf olanına bakılır, böylece tek yandaki gerçek bir
    /// sinyal etek sanılmaz. Aynı bin'deki sinyal ve gürültü birlikte iner,
    /// aralarındaki fark değişmez.
    #[inline(never)]
    fn track_lo(&mut self, db: &mut [f32], dial: Option<u64>) {
        let c = N / 2;
        // Bant değişti: eteğin yüksekliği de değişir, çabuk öğren
        if let Some(d) = dial {
            if d.abs_diff(self.lo_dial) > 300_000 {
                self.lo_fast = LO_FAST;
            }
            self.lo_dial = d;
        }
        let k = if self.lo_fast > 0 { 0.15 } else { 0.02 };
        self.lo_fast = self.lo_fast.saturating_sub(1);
        for j in 1..=LO_REF {
            let (l, r) = (db[c - j], db[c + j]);
            let v = if j <= 2 { (l + r) * 0.5 } else { l.min(r) + 2.0 };
            let a = &mut self.lo_avg[j];
            // Adım sınırlı: bant değişirkenki kısa sıçramalar ölçüyü bozmasın
            *a = if a.is_nan() { v } else { *a + (v - *a).clamp(-8.0, 8.0) * k };
        }
        let base = self.lo_base();
        for j in 1..=LO_SKIRT {
            let a = &self.lo_avg;
            let e = if j <= 2 { a[j] } else { (a[j - 1] + a[j] + a[j + 1]) / 3.0 } - base;
            let e = e.clamp(0.0, 30.0);
            db[c - j] -= e;
            db[c + j] -= e;
        }
    }

    fn lo_base(&self) -> f32 {
        let far = &self.lo_avg[LO_SKIRT + 1..=LO_REF];
        far.iter().sum::<f32>() / far.len() as f32
    }

    /// Tanı: LO'dan uzaklığa (bin) göre eteğin yüksekliği (dB)
    pub fn lo_report(&self) -> String {
        let base = self.lo_base();
        let v: Vec<String> = [1, 2, 3, 4, 6, 8, 12, 16, 20, 24]
            .iter()
            .map(|&j| format!("{j}:{:.0}", self.lo_avg[j] - base))
            .collect();
        format!("etek (bin:dB) {}", v.join(" "))
    }

    /// Yeni bir spektrum karesini çizer ve şelaleye bir satır ekler.
    pub fn frame(&mut self, fb: &mut Framebuffer, db: &mut [f32], zoom: u32, dial: Option<u64>) {
        // Büyütme değişirken eski büyütmeyle hesaplanmış kareler atlanır
        if zoom != self.view.zoom {
            return;
        }
        // ×1'de LO'nun gürültü eteğini düzleştir, DC'yi komşu bin'lerle ört
        if zoom == 1 {
            self.track_lo(db, dial);
            let (c, w) = (N / 2, LO_GAP);
            let edge = (db[c - w - 2] + db[c - w - 1] + db[c + w + 1] + db[c + w + 2]) / 4.0;
            for v in &mut db[c - w..=c + w] {
                *v = edge;
            }
        }

        let a = self.set.smooth as f32 / 100.0;
        for x in 0..W {
            let b0 = x * N / W;
            let b1 = ((x + 1) * N / W).max(b0 + 1);
            self.col[x] = db[b0..b1].iter().cloned().fold(f32::MIN, f32::max);
            self.smooth[x] = self.smooth[x] * a + self.col[x] * (1.0 - a);
        }

        // Gürültü tabanı: sütunların %20'lik dilimi; yavaşça izlenir
        self.sorted.copy_from_slice(&self.col);
        self.sorted.sort_unstable_by(|a, b| a.total_cmp(b));
        let nf = self.sorted[W / 5];
        self.floor += (nf - self.floor) * 0.05;
        // Alt sınır gürültü tabanının ~15 dB altında (iz panelin dibine yapışmasın),
        // 5 dB adımlarla ve histerezisle değişir (ızgara etiketleri oynamasın)
        let target = self.floor - 15.0;
        let want = (target / 5.0).floor() * 5.0;
        if (want - self.bottom).abs() >= 5.0 && (target - self.bottom - 2.5).abs() > 4.0 {
            self.bottom = want;
        }

        let key = (self.bottom as i32, self.pb, self.set.spec_range);
        let layers_changed = self.layers_for != Some(key);
        if layers_changed {
            self.build_layers();
            self.layers_for = Some(key);
            self.full_redraw = true;
        }
        if layers_changed || self.over_for != Some(dial.unwrap_or(0)) {
            self.build_overlay(dial);
            self.over_for = Some(dial.unwrap_or(0));
        }

        if !self.spectrum_hidden {
            let t0 = std::time::Instant::now();
            self.draw_spectrum(fb);
            self.t_spec_us += t0.elapsed().as_micros() as u64;
        }

        // Şelale satırı her wf_every karede bir; aradaki karelerin en büyüğü
        for x in 0..W {
            self.wf_acc[x] = self.wf_acc[x].max(self.col[x]);
        }
        self.wf_count += 1;
        if self.wf_count >= self.set.wf_every as u32 && self.wf_h > 1 {
            let t1 = std::time::Instant::now();
            let acc = core::mem::take(&mut self.wf_acc);
            self.waterfall_line(fb, &acc, dial);
            self.wf_acc = acc;
            self.wf_acc.fill(f32::MIN);
            self.wf_count = 0;
            self.t_wf_us += t1.elapsed().as_micros() as u64;
            self.wf_lines += 1;
        }
    }

    /// Spektrumu çizer: her sütunda yalnız önceki kareye göre değişebilecek
    /// pikseller yazılır; renkler önceden hazırlanmış katmanlardan gelir.
    // Xtensa LLVM 'Cannot select: Constant' hatasından kaçınmak için satır içine alınmaz
    #[inline(never)]
    fn draw_spectrum(&mut self, fb: &mut Framebuffer) {
        let range = self.set.spec_range as f32;
        let bottom = self.bottom;
        let y_bot = SPEC_Y + SPEC_H - 3;
        let to_y = |v: f32| -> usize {
            let t = ((v - bottom) / range).clamp(0.0, 1.0);
            y_bot - (t * (SPEC_H - 8) as f32) as usize
        };
        core::mem::swap(&mut self.ty, &mut self.pty);
        core::mem::swap(&mut self.seg, &mut self.pseg);
        let mut prev = to_y(self.smooth[0]);
        let v = self.view;
        for x in 0..W {
            if v.in_lo(x) {
                // LO bölgesinde iz yok
                self.ty[x] = SPEC_Y + SPEC_H;
                self.seg[x] = (usize::MAX, 0);
                let after = v.lo_region().map_or(x, |(_, b)| b + 1).min(W - 1);
                prev = to_y(self.smooth[after]);
                continue;
            }
            let y = to_y(self.smooth[x]);
            self.ty[x] = y;
            self.seg[x] = if prev < y { (prev, y) } else { (y, prev) };
            prev = y;
        }

        let full = self.full_redraw;
        self.full_redraw = false;
        let cursor = self.cursor;
        for x in 0..W {
            let (s0, s1) = self.seg[x];
            let ty = self.ty[x];
            let (lo, hi) = if full || self.force[x] {
                (SPEC_Y, SPEC_Y + SPEC_H - 1)
            } else {
                let (p0, p1) = self.pseg[x];
                let lo = s0.min(p0).max(SPEC_Y);
                let hi = s1.max(p1).max(ty.min(self.pty[x])).min(SPEC_Y + SPEC_H - 1);
                if lo > hi {
                    continue;
                }
                (lo, hi)
            };
            self.force[x] = false;
            let is_cursor = cursor == Some(x);
            for y in lo..=hi {
                let li = (y - SPEC_Y) * W + x;
                let ov = self.over.buf[li];
                fb.buf[y * W + x] = if is_cursor {
                    th::CY
                } else if ov != 0 {
                    ov
                } else if y >= s0 && y <= s1 {
                    th::CY
                } else if y > ty {
                    self.bgfill.buf[li]
                } else {
                    self.bg.buf[li]
                };
            }
        }
    }

    // Xtensa LLVM 'Cannot select: Constant' hatasından kaçınmak için satır içine alınmaz
    #[inline(never)]
    fn waterfall_line(&mut self, fb: &mut Framebuffer, col: &[f32], dial: Option<u64>) {
        // Frekans değiştiyse eski satırları yatayda kaydır ki sinyaller hizalı kalsın
        // Kayma tam piksel kadar yapılır; artan Hz'ler sonraki kaymaya kalır.
        // wf_dial, kesirli Hz/piksel (×8'de 7.5, ×16'da 3.75) için Hz × 4 birimindedir.
        let z = self.view.zoom as i64;
        match (dial, self.wf_dial) {
            (Some(d), Some(old4)) => {
                let d4 = d as i64 * 4;
                // piksel = Δ(Hz) · zoom / 60 = Δ(Hz×4) · zoom / 240
                let shift = (old4 - d4) * z / 240;
                if shift != 0 {
                    shift_rows(fb, shift, self.wf_h);
                    self.wf_dial = Some(old4 - shift * 240 / z);
                }
            }
            (Some(d), None) => self.wf_dial = Some(d as i64 * 4),
            (None, _) => {}
        }
        let start = WF_Y * W;
        let end = (WF_Y + self.wf_h - 1) * W;
        fb.buf.copy_within(start..end, start + W);
        let lo = self.floor - 3.0 - self.set.wf_bright as f32;
        let span = self.set.wf_span as f32;
        for x in 0..W {
            fb.buf[start + x] = if self.view.in_lo(x) {
                th::LO_BG
            } else {
                let t = ((col[x] - lo) / span).clamp(0.0, 1.0);
                self.palette[(t * 255.0) as usize]
            };
        }
    }
}

/// Bir katmanı ekranın `y` satırından başlayarak kopyalar.
fn blit(fb: &mut Framebuffer, layer: &Framebuffer, y: usize) {
    let n = layer.h.min(fb.h.saturating_sub(y)) * W;
    fb.buf[y * W..y * W + n].copy_from_slice(&layer.buf[..n]);
}

/// Şelaleyi yatayda `shift` piksel kaydırır (+ sağa), açılan yeri siyah yapar.
fn shift_rows(fb: &mut Framebuffer, shift: i64, h: usize) {
    let s = shift.unsigned_abs() as usize;
    for y in WF_Y..WF_Y + h {
        let row = &mut fb.buf[y * W..(y + 1) * W];
        if s >= W {
            row.fill(0);
        } else if shift > 0 {
            row.copy_within(0..W - s, s);
            row[..s].fill(0);
        } else {
            row.copy_within(s..W, 0);
            row[W - s..].fill(0);
        }
    }
}

// ------------------------------------------------------------ band penceresi
// Spektrum + ölçek + şelale alanının üstünde açılır; açıkken o alan çizilmez.

const BP_X: i32 = 16;
const BP_Y: i32 = SPEC_Y as i32 + 22;
const BP_W: i32 = W as i32 - 32;
const BP_H: i32 = 210;
const BB_W: i32 = 114;
const BB_H: i32 = 62;
const BB_GAP: i32 = 12;
const BB_COLS: usize = 6;

/// Band penceresindeki "SET" (görüntü ayarları) düğmesinin sırası
pub const SET_BUTTON: usize = crate::bands::BANDS.len();

fn band_button_rect(i: usize) -> (i32, i32) {
    let col = (i % BB_COLS) as i32;
    let row = (i / BB_COLS) as i32;
    (BP_X + 14 + col * (BB_W + BB_GAP), BP_Y + 52 + row * (BB_H + BB_GAP))
}

/// `missing`: QMX'in geçmediği bantlar (bit i); soluk gösterilir ama basılabilir
pub fn draw_band_popup(fb: &mut Framebuffer, current: Option<usize>, missing: u16) {
    gfx::fill(fb, 0, SPEC_Y as i32, W as i32, (WF_Y + WF_H - SPEC_Y) as i32, th::BG);
    rrect(fb, BP_X - 1, BP_Y - 1, BP_W + 2, BP_H + 2, 11, th::CY);
    rrect(fb, BP_X, BP_Y, BP_W, BP_H, 10, th::PN);
    text(fb, &F_B16, BP_X + 16, BP_Y + 30, "Band", th::TX);
    text_r(fb, &F_R14, BP_X + BP_W - 16, BP_Y + 30, "tap outside to close", th::MU);
    for (i, b) in crate::bands::BANDS.iter().enumerate() {
        let (x, y) = band_button_rect(i);
        let sel = current == Some(i);
        let gone = missing & (1 << i) != 0 && !sel;
        let (bg, fg, sub) = if sel {
            (th::AM, th::ON_AM, th::ON_AM)
        } else if gone {
            (th::PN, th::LN, th::LN)
        } else {
            (th::PN2, th::TX, th::MU)
        };
        rrect(fb, x, y, BB_W, BB_H, 8, bg);
        text_c(fb, &F_B30, x + BB_W / 2, y + 36, b.name, fg);
        text_c(fb, &F_R11, x + BB_W / 2, y + 54, if gone { "not on QMX" } else { "m" }, sub);
    }
    let (x, y) = band_button_rect(SET_BUTTON);
    rrect(fb, x, y, BB_W, BB_H, 8, th::PN2);
    text_c(fb, &F_B16, x + BB_W / 2, y + 30, "DISPLAY", th::CY);
    text_c(fb, &F_R11, x + BB_W / 2, y + 48, "settings", th::MU);
}

/// Band penceresinde dokunulan yer: Some(Some(i)) düğme, Some(None) pencere içi boşluk,
/// None pencere dışı.
pub fn band_popup_hit(x: i32, y: i32) -> Option<Option<usize>> {
    if x < BP_X || x >= BP_X + BP_W || y < BP_Y || y >= BP_Y + BP_H {
        return None;
    }
    Some((0..=SET_BUTTON).find(|&i| {
        let (bx, by) = band_button_rect(i);
        x >= bx && x < bx + BB_W && y >= by && y < by + BB_H
    }))
}

/// Pencere kapanınca altında kalan alanı temizler (spektrum ve şelale yeniden dolar).
pub fn clear_band_popup(fb: &mut Framebuffer) {
    gfx::fill(fb, 0, SPEC_Y as i32, W as i32, (WF_Y + WF_H - SPEC_Y) as i32, th::BG);
    gfx::fill(fb, 0, WF_Y as i32, W as i32, WF_H as i32, 0);
}

// ------------------------------------------------------------- ayar paneli
// Spektrum + ölçek alanının üstünde açılır; şelale altta akmaya devam eder.

const SP_Y: i32 = SPEC_Y as i32;
const SP_H: i32 = (WF_Y - SPEC_Y) as i32 - 2;
const SP_ROW0: i32 = SP_Y + 34;
const SP_ROW_H: i32 = 42;
const SP_COL_W: i32 = 392;
const SP_MINUS_X: i32 = 150;
const SP_PLUS_X: i32 = 316;
const SP_BTN: (i32, i32) = (48, 34);
const SP_RESET: (i32, i32, i32, i32) = (W as i32 - 112, SP_Y + 6, 100, 24);
const SP_STATION: (i32, i32, i32, i32) = (W as i32 - 290, SP_Y + 6, 166, 24);

const SET_LABELS: [&str; 6] = [
    "WF bright",
    "WF contrast",
    "Spec range",
    "WF speed",
    "Palette",
    "Smoothing",
];

pub enum SettingsHit {
    Step(usize, bool),
    Reset,
    Station,
    Inside,
    Outside,
}

fn set_cell(i: usize) -> (i32, i32) {
    (8 + (i % 2) as i32 * SP_COL_W, SP_ROW0 + (i / 2) as i32 * SP_ROW_H)
}

fn set_value(s: &Settings, i: usize) -> String {
    match i {
        0 => format!("{:+} dB", s.wf_bright),
        1 | 2 => format!("{} dB", s.get(i)),
        3 => format!("{:.0} /s", 23.4 / s.wf_every as f32),
        4 => PALETTES[s.palette as usize].0.to_string(),
        _ => format!("{}%", s.smooth),
    }
}

pub fn draw_settings(fb: &mut Framebuffer, s: &Settings) {
    gfx::fill(fb, 0, SP_Y, W as i32, SP_H + 2, th::BG);
    rrect(fb, 0, SP_Y, W as i32, SP_H, 10, th::CY);
    rrect(fb, 1, SP_Y + 1, W as i32 - 2, SP_H - 2, 9, th::PN);
    text(fb, &F_B16, 14, SP_Y + 24, "Display settings", th::TX);
    text(fb, &F_R14, 170, SP_Y + 24, "tap the waterfall to close", th::MU);
    let (rx, ry, rw, rh) = SP_RESET;
    rrect(fb, rx, ry, rw, rh, 12, th::PN2);
    text_c(fb, &F_B14, rx + rw / 2, ry + 17, "Reset", th::TX);
    let (sx, sy, sw, sh) = SP_STATION;
    rrect(fb, sx, sy, sw, sh, 12, th::PN2);
    text_c(fb, &F_B14, sx + sw / 2, sy + 17, "Callsign & clock", th::CY);

    for i in 0..6 {
        let (x, y) = set_cell(i);
        text(fb, &F_B14, x + 8, y + 23, SET_LABELS[i], th::MU);
        for (bx, sym) in [(SP_MINUS_X, if i == 4 { "<" } else { "−" }), (SP_PLUS_X, if i == 4 { ">" } else { "+" })] {
            rrect(fb, x + bx, y, SP_BTN.0, SP_BTN.1, 8, th::PN2);
            text_c(fb, &F_B16, x + bx + SP_BTN.0 / 2, y + 23, sym, th::CY);
        }
        let v = set_value(s, i);
        let cx = x + (SP_MINUS_X + SP_BTN.0 + SP_PLUS_X) / 2;
        text_c(fb, &F_B16, cx, y + 23, &v, th::TX);
    }
}

pub fn settings_hit(x: i32, y: i32) -> SettingsHit {
    if y < SP_Y || y >= SP_Y + SP_H {
        return SettingsHit::Outside;
    }
    let (rx, ry, rw, rh) = SP_RESET;
    if x >= rx && x < rx + rw && y >= ry - 4 && y < ry + rh + 4 {
        return SettingsHit::Reset;
    }
    let (sx, sy, sw, sh) = SP_STATION;
    if x >= sx && x < sx + sw && y >= sy - 4 && y < sy + sh + 4 {
        return SettingsHit::Station;
    }
    for i in 0..6 {
        let (cx, cy) = set_cell(i);
        for (bx, up) in [(SP_MINUS_X, false), (SP_PLUS_X, true)] {
            if x >= cx + bx - 8 && x < cx + bx + SP_BTN.0 + 8 && y >= cy - 4 && y < cy + SP_BTN.1 + 4 {
                return SettingsHit::Step(i, up);
            }
        }
    }
    SettingsHit::Inside
}

// ------------------------------------------------------ istasyon penceresi
// Çağrı işareti (dokunmatik klavye) ve elle UTC saati. Band penceresinin
// yerinde açılır; açıkken spektrum/şelale çizilmez.

const ST_Y: i32 = SPEC_Y as i32;
const ST_H: i32 = (WF_Y + WF_H) as i32 - SPEC_Y as i32 - 2;
const KB_ROWS: [&str; 4] = ["1234567890", "QWERTYUIOP", "ASDFGHJKL/", "ZXCVBNM"];
const KB_X: i32 = 30;
const KB_COL: i32 = 74;
const KB_W: i32 = 68;
const KB_H: i32 = 36;
const KB_Y: i32 = ST_Y + 72;
const KB_STEP: i32 = 41;
const ST_TIME_Y: i32 = KB_Y + 4 * KB_STEP + 6;
const ST_BTN_H: i32 = 44;
const ST_CANCEL: (i32, i32) = (476, 140);
const ST_SAVE: (i32, i32) = (630, 150);
/// Saat satırı: (x, genişlik) — saat −/+, dakika −/+, AYARLA
const ST_HM: [i32; 4] = [150, 206, 350, 406];
const ST_SET: (i32, i32) = (560, 220);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum StationHit {
    Key(char),
    Del,
    Cancel,
    Save,
    Hour(bool),
    Min(bool),
    SetTime,
    Inside,
    Outside,
}

fn kb_rect(row: usize, col: usize) -> (i32, i32) {
    (KB_X + col as i32 * KB_COL, KB_Y + row as i32 * KB_STEP)
}

/// Klavyedeki DEL tuşu: son sıranın sağında, üç tuş genişliğinde
fn del_rect() -> (i32, i32, i32) {
    let (x, y) = kb_rect(3, 7);
    (x, y, 3 * KB_COL - (KB_COL - KB_W))
}

/// `call`: düzenlenen çağrı işareti, `hh`/`mm`: kurulacak UTC saati
pub fn draw_station(fb: &mut Framebuffer, call: &str, hh: u32, mm: u32) {
    gfx::fill(fb, 0, ST_Y, W as i32, ST_H + 2, th::BG);
    rrect(fb, 0, ST_Y, W as i32, ST_H, 10, th::CY);
    rrect(fb, 1, ST_Y + 1, W as i32 - 2, ST_H - 2, 9, th::PN);
    text(fb, &F_B16, 16, ST_Y + 26, "Station", th::TX);
    text(fb, &F_R11, 16, ST_Y + 46, "callsign", th::MU);
    // Çağrı işareti kutusu
    rrect(fb, 120, ST_Y + 10, 340, 50, 8, th::BG);
    let x = text(fb, &F_B30, 134, ST_Y + 46, call, th::AM);
    if call.len() < 12 {
        gfx::fill(fb, x + 3, ST_Y + 48, 16, 3, th::AM);
    }
    for ((bx, bw), l, bg, fg) in [(ST_CANCEL, "CANCEL", th::PN2, th::TX), (ST_SAVE, "SAVE", th::CY, th::ON_CY)] {
        rrect(fb, bx, ST_Y + 13, bw, ST_BTN_H, 8, bg);
        text_c(fb, &F_B16, bx + bw / 2, ST_Y + 41, l, fg);
    }
    // Klavye
    for (r, row) in KB_ROWS.iter().enumerate() {
        for (c, ch) in row.chars().enumerate() {
            let (x, y) = kb_rect(r, c);
            rrect(fb, x, y, KB_W, KB_H, 6, th::PN2);
            let mut b = [0u8; 4];
            text_c(fb, &F_B16, x + KB_W / 2, y + 25, ch.encode_utf8(&mut b), th::TX);
        }
    }
    let (dx, dy, dw) = del_rect();
    rrect(fb, dx, dy, dw, KB_H, 6, th::PN2);
    text_c(fb, &F_B16, dx + dw / 2, dy + 25, "DEL", th::AM);
    // Saat satırı
    let y = ST_TIME_Y;
    text(fb, &F_B14, 30, y + 26, "UTC", th::MU);
    text_c(fb, &F_B30, 104, y + 34, &format!("{hh:02}"), th::TX);
    text_c(fb, &F_B30, 278, y + 34, ":", th::MU);
    text_c(fb, &F_B30, 304 - 0, y + 34, &format!("{mm:02}"), th::TX);
    for (i, &bx) in ST_HM.iter().enumerate() {
        rrect(fb, bx, y, 48, KB_H, 6, th::PN2);
        text_c(fb, &F_B16, bx + 24, y + 25, if i % 2 == 0 { "−" } else { "+" }, th::CY);
    }
    let (sx, sw) = ST_SET;
    rrect(fb, sx, y, sw, KB_H, 6, th::AM);
    text_c(fb, &F_B16, sx + sw / 2, y + 25, "SET CLOCK at :00", th::ON_AM);
}

pub fn station_hit(x: i32, y: i32) -> StationHit {
    if y < ST_Y || y >= ST_Y + ST_H {
        return StationHit::Outside;
    }
    let inside = |bx: i32, by: i32, bw: i32, bh: i32| x >= bx - 3 && x < bx + bw + 3 && y >= by - 2 && y < by + bh + 2;
    if inside(ST_CANCEL.0, ST_Y + 13, ST_CANCEL.1, ST_BTN_H) {
        return StationHit::Cancel;
    }
    if inside(ST_SAVE.0, ST_Y + 13, ST_SAVE.1, ST_BTN_H) {
        return StationHit::Save;
    }
    for (r, row) in KB_ROWS.iter().enumerate() {
        for (c, ch) in row.chars().enumerate() {
            let (bx, by) = kb_rect(r, c);
            if inside(bx, by, KB_W, KB_H) {
                return StationHit::Key(ch);
            }
        }
    }
    let (dx, dy, dw) = del_rect();
    if inside(dx, dy, dw, KB_H) {
        return StationHit::Del;
    }
    for (i, &bx) in ST_HM.iter().enumerate() {
        if inside(bx, ST_TIME_Y, 48, KB_H) {
            let up = i % 2 == 1;
            return if i < 2 { StationHit::Hour(up) } else { StationHit::Min(up) };
        }
    }
    if inside(ST_SET.0, ST_TIME_Y, ST_SET.1, KB_H) {
        return StationHit::SetTime;
    }
    StationHit::Inside
}

/// Üst şeritteki UTC saatine dokunuldu mu (istasyon penceresini açar)
pub fn utc_at(x: i32, y: i32) -> bool {
    y < TOP_H + 6 && (UTC_X - 8..UTC_X + 136).contains(&x)
}
