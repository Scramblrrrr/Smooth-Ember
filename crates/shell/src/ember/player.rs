//! Static playback status. The compositor can keep this surface until a track,
//! artwork or playback change, without polling a timeline or the audio mixer.
use super::*;
use smooth_core::{color::readable, date::countdown};

pub(super) fn paint(p: &Painter, st: &State, col: Color, tint: f32) {
    let track = st.track.as_ref();
    let artwork = st.cfg.look.ember_artwork;
    let cover = st.cover.as_ref().filter(|_| artwork && track.is_some());
    let accent = readable(col);
    let card = rect(1., 1., 518., 134.);
    // Etched rim and a soft reflection of the sleeve in smoked glass.
    let white = Color::WHITE;
    let base = tint.clamp(0.45, 0.88);
    p.fill_gradient(card, 32., &[(0., rgb(0x39393e).alpha(base + 0.08)), (0.5, rgb(0x242428).alpha(base)), (1., rgb(0x18181b).alpha(base + 0.09))], false);
    if artwork {
        p.fill_gradient(card, 32., &[(0., accent.alpha(0.18)), (0.28, accent.alpha(0.06)), (0.75, accent.alpha(0.))], true);
    }
    p.stroke(card, 32., 1., white.alpha(0.22));
    p.fill_gradient(rect(32., 1., 456., 1.2), 0., &[(0., white.alpha(0.)), (0.18, white.alpha(0.52)), (0.94, white.alpha(0.))], true);

    if artwork {
        let art = rect(17., 17., 102., 102.);
        p.fill(art.offset(0., 3.), 19., Color::BLACK.alpha(0.14));
        p.fill(art, 19., rgb(0x151518));
        if let Some((_, image, _)) = cover {
            p.image(image, art, 19., 1.);
        } else {
            // A small LP instead of a missing glyph or a low-res app icon.
            p.fill_gradient(art, 19., &[(0., accent.alpha(0.34)), (1., accent.alpha(0.06))], false);
            p.circle(68., 68., 35., rgb(0x141418));
            for radius in [34., 28., 23., 18.] {
                p.arc(68., 68., radius, 1., 0., 1., white.alpha(0.13));
            }
            p.circle(68., 68., 13., accent);
            p.circle(68., 68., 3., rgb(0x151518));
        }
        p.stroke(art, 19., 1., white.alpha(0.2));
    }

    let x = if artwork { 142. } else { 28. };
    let width = 492. - x;
    let (state, heights) = match track.map(|t| t.playing) {
        Some(true) => ("NOW PLAYING", [7., 15., 10., 18., 9.]),
        Some(false) => ("PAUSED", [4., 4., 4., 4., 4.]),
        None => ("MEDIA", [3., 3., 3., 3., 3.]),
    };
    for (i, h) in heights.into_iter().enumerate() {
        p.fill(rect(x + 5. * i as f32, 34. - h / 2., 3., h), 1.5, accent);
    }
    label(p, state, x + 34., 33., width - 148., 13.5, 650, accent.mix(white, 0.24), Align::Left);
    if let Some(t) = track.filter(|t| (1.0..86400.0).contains(&t.duration)) {
        label(p, &countdown(t.duration.round() as i64), 388., 33., 104., 15., 500, white.alpha(0.72), Align::Right);
    }
    let title = track.map_or("Nothing playing", |t| &t.title);
    let artist = track.map_or("Start playback to see track details", |t| &t.artist);
    let title_size = if p.measure(title, 27., 600) > width { 23. } else { 27. };
    label(p, title, x, if artist.is_empty() { 81. } else { 66. }, width, title_size, 600, white, Align::Left);
    label(p, artist, x, 100., width, 19., 450, white.alpha(0.76), Align::Left);
}
