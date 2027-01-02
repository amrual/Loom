use super::{ask, host, int, list, motion_tests, num, read, text};
use crate::page::{Output, frame::Writer, observe, step, with_page_snapshot};
use loom_runtime::{identity::InstanceId, model::Frame};

const NO: &[u8] = &[1];
const YES: &[u8] = &[2];
const NULL: &[u8] = &[0];

struct Deck(u64);

impl Drop for Deck {
    fn drop(&mut self) {
        assert!(crate::free(self.0));
    }
}

#[derive(Debug, PartialEq)]
struct Summary {
    next: f64,
    fades: bool,
    parks: bool,
    pending: Vec<u64>,
    landed: Vec<u64>,
    pictures: Vec<u32>,
}

const REST: Summary = Summary { next: f64::INFINITY, fades: false, parks: false, pending: vec![], landed: vec![], pictures: vec![] };

struct Reply(Vec<u8>, usize);

impl Reply {
    fn take<const N: usize>(&mut self) -> [u8; N] {
        self.1 += N;
        self.0[self.1 - N..self.1].try_into().unwrap()
    }

    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.take())
    }

    fn u64(&mut self) -> u64 {
        u64::from_le_bytes(self.take())
    }

    fn f64(&mut self) -> f64 {
        f64::from_le_bytes(self.take())
    }

    fn ids(&mut self) -> Vec<u64> {
        (0..self.u32()).map(|_| self.u64()).collect()
    }

    fn photos(&mut self) -> Vec<(u64, String, [f64; 2])> {
        let mut photos = Vec::new();
        while !self.is_over() {
            let (element, length) = (self.u64(), self.u32() as usize);
            let name = String::from_utf8(self.0[self.1..][..length].to_vec()).unwrap();
            self.1 += length;
            photos.push((element, name, [self.f64(), self.f64()]));
        }
        photos
    }

    fn summary(&mut self) -> Summary {
        let (next, [flags], pending, landed) = (self.f64(), self.take(), self.ids(), self.ids());
        Summary { next, fades: flags & 1 != 0, parks: flags & 2 != 0, pending, landed, pictures: (0..self.u32()).map(|_| self.u32()).collect() }
    }

    fn is_over(&self) -> bool {
        self.1 == self.0.len()
    }
}

fn seen(id: u64, request: &[Vec<u8>]) -> Option<Reply> {
    Some(Reply(read(observe(id, Some(&[b"LPI1".to_vec(), list(request)].concat())))?, 0))
}

fn drop_look() -> Vec<u8> {
    list(&[num(0.6), num(0.3), num(0.2), YES.to_vec()])
}

impl Deck {
    fn open() -> Self {
        let packet = [b"LPS1LPI1".to_vec(), list(&[text("flightDeck")])].concat();
        let answer = step(0, Some(&packet), Output::Advance);
        assert_eq!(answer.state, crate::DONE);
        Self(answer.id)
    }

    fn tell(&self, request: &[Vec<u8>]) -> Option<Reply> {
        Some(Reply(ask(self.0, request)?, 0))
    }

    fn launch(&self, id: &str, now: f64, parks: bool, picture: Option<usize>, conceals: Vec<u8>, pages: &[u64]) -> Option<(u64, Summary)> {
        let mut reply = self.tell(&[
            text("launch"),
            num(now),
            text(id),
            list(&[20, 10, 200, 40].map(int)),
            num(12.),
            NULL.to_vec(),
            list(&[list(&[text("baseline"), num(32.), num(31.)])]),
            if parks { YES } else { NO }.to_vec(),
            num(1.),
            drop_look(),
            picture.map_or(NULL.to_vec(), int),
            conceals,
            list(&pages.iter().map(|&page| int(page as usize)).collect::<Vec<_>>()),
        ])?;
        Some((reply.u64(), reply.summary()))
    }

    fn summary(&self) -> Summary {
        seen(self.0, &[text("summary")]).unwrap().summary()
    }

    fn step(&self, now: f64, pages: &[u64]) -> (bool, Summary) {
        let pages = pages.iter().map(|&page| int(page as usize)).collect::<Vec<_>>();
        let mut reply = self.tell(&[text("step"), num(now), list(&pages)]).unwrap();
        (reply.take() == [1], reply.summary())
    }

    fn asks(&self, what: &str, about: Vec<u8>) -> Reply {
        seen(self.0, &[text(what), about]).unwrap()
    }

    fn has(&self, what: &str, id: &str) -> bool {
        self.asks(what, text(id)).take() == [1]
    }

    fn catch(&self, page: u64, now: f64, placement: [f64; 6]) -> Vec<u8> {
        let visible = list(&[0, 0, 400, 300].map(int));
        ask(page, &[text("catch"), int(self.0 as usize), num(now), num(now), list(&placement.map(num)), visible]).unwrap()
    }

    fn conceal(&self, page: u64, now: f64) -> (u8, Vec<u64>, Vec<u64>) {
        let mut reply = seen(page, &[text("conceal"), list(&[]), int(self.0 as usize), num(0.), num(0.), num(now)]).unwrap();
        let ([changes], landing, hidden) = (reply.take(), reply.ids(), reply.ids());
        assert!(reply.is_over());
        (changes, landing, hidden)
    }
}

fn open_page(source: &str) -> u64 {
    host::tests::hosted_document(&motion_tests::test_document(source), 1)
}

fn draw(page: u64, now: f64) {
    let surface = list(&[int(400), int(300), num(now), int(1), int(1), int(0), int(1), int(1)]);
    ask(page, &[text("render"), surface, list(&[])]).unwrap();
}

fn send(page: u64, now: f64, name: &str) {
    ask(page, &[text("send"), num(now), list(&[int(1), text(name), list(&[])])]).unwrap();
    draw(page, now);
}

fn named(page: u64, name: &str) -> u64 {
    seen(page, &[text("namedLayer"), text(name)]).unwrap().u64()
}

fn caught(changed: bool, landed: &[u64], photos: &[(u64, &str, [f64; 2])]) -> Vec<u8> {
    let mut out = Writer(vec![changed.into()]);
    out.count(landed.len()).unwrap();
    landed.iter().for_each(|&id| out.u64(id).unwrap());
    for (element, name, size) in photos {
        out.u64(*element).unwrap();
        out.string(name).unwrap();
        out.floats(size).unwrap();
    }
    out.0
}

fn cover(page: u64, element: u64) -> Option<(u32, Frame, f64)> {
    with_page_snapshot(page, |snapshot| {
        let at = snapshot.layout.mounted_instance(InstanceId(element))?;
        let cover = snapshot.layout.flight_cover(snapshot.layout.element(at as usize)?)?;
        Some((cover.picture, cover.crop, cover.opacity))
    })
    .unwrap()
}

const PLAIN: [f64; 6] = [1., 0., 0., 1., 0., 0.];

const HISTORY: &str = r##"
state rows = [1]
state heard = ""
VStack(alignment: .leading, spacing: 0) {
    for k in rows key k {
        ZStack { Image("peer:\(k)").frame(width: 50, height: 40).padding(leading: 10, top: 20).id("photo\(k)") }
            .frame(width: 50, height: 40).flightTarget("send", hold: 0.2, standIn: true)
            .onFlight { heard = "\(landing.x) \(landing.since)" }.id("row\(k)")
    }
    Text(heard).id("heard")
}
on append() { rows.append(2) }
"##;

#[test]
fn a_flight_crosses_the_bridge_from_its_launch_to_the_last_picture() {
    let page = open_page(HISTORY);
    draw(page, 0.);
    let deck = Deck::open();
    let (serial, summary) = deck.launch("send", 0., true, Some(42), NULL.to_vec(), &[page]).unwrap();
    let waiting = || Summary { next: 1., parks: true, pending: vec![serial], pictures: vec![42], ..REST };
    assert_eq!((&summary, deck.summary()), (&waiting(), waiting()));
    assert!(deck.has("pending", "send") && !deck.has("landing", "send") && !deck.has("pending", "other"));
    assert_eq!(deck.asks("picture", text(&format!("loom.flight:{serial}"))).u32(), 42);
    assert_eq!(deck.asks("picture", text("loom.flight:9")).u32(), 0);
    let mut parked = deck.asks("parked", num(0.));
    let look = [20., 10., 200., 40., 12., 0.6, 0.3, 0.2, 0.];
    assert_eq!((parked.u32(), [(); 9].map(|()| parked.f64()), parked.take(), parked.is_over()), (42, look, [1, 0], true));
    assert!(deck.catch(page, 0., PLAIN).ends_with(&caught(false, &[], &[])), "the rows of the launch are no targets");

    send(page, 0.1, "append");
    let (row, photo) = (named(page, "row2"), named(page, "photo2"));
    let landed = Summary { next: 0.1 + 0.05, landed: vec![serial], pictures: vec![42], ..REST };
    let photos = [(photo, "peer:2", [40., 20.])];
    assert!(deck.catch(page, 0.1, [1., 0., 0., 1., 0., 100.]).ends_with(&caught(true, &[row], &photos)));
    assert_eq!(deck.summary(), landed);
    assert!(deck.has("landing", "send") && !deck.has("pending", "send") && deck.asks("parked", num(0.1)).is_over());

    let judge = |now, state| {
        let states = list(&[list(&[int(photo as usize), int(state)])]);
        seen(page, &[text("standIns"), int(deck.0 as usize), num(now), states]).unwrap().summary()
    };
    assert_eq!(judge(0.1, 1).pictures, [42]);
    assert_eq!(deck.conceal(page, 0.1), (1, vec![row], vec![]));
    assert_eq!(deck.conceal(page, 0.1), (0, vec![row], vec![]));
    draw(page, 0.1);
    let crop = Frame { x: 0.2, y: 0.5, width: 0.8, height: 0.5 };
    assert_eq!(cover(page, photo), Some((42, crop, 1.)));

    let (due, summary) = deck.step(0.12, &[page]);
    assert!(!due && summary.next == 0.1 + 0.05, "{summary:?}");
    let (due, summary) = deck.step(0.31, &[page]);
    assert_eq!((due, summary), (true, Summary { next: 0.31 + 0.05, pictures: vec![42], ..REST }));
    let waiting = |now| seen(page, &[text("standIns"), int(deck.0 as usize), num(now)]).unwrap().photos();
    assert_eq!(waiting(0.31), [(photo, "peer:2".to_owned(), [40., 20.])]);
    assert_eq!(judge(0.31, 2), Summary { next: 0.31 + 0.1, fades: true, pictures: vec![42], ..REST });
    assert!(waiting(0.31).is_empty(), "a picture that fades is not asked for again");
    assert_eq!(deck.conceal(page, 0.36), (1, vec![], vec![]), "the cover fades");
    draw(page, 0.36);
    assert!(cover(page, photo).is_some_and(|(_, _, opacity)| opacity > 0. && opacity < 1.));
    assert_eq!(deck.step(0.5, &[page]).1, REST);
    assert_eq!([(); 2].map(|()| deck.conceal(page, 0.5).0), [1, 0]);
    draw(page, 0.5);
    assert_eq!(cover(page, photo), None);
    assert!(crate::free(page));
}

#[test]
fn the_source_of_a_flight_stays_hidden_until_the_target_has_it_or_leaves() {
    let source = open_page(r##"Rect().fill("#ff0000").frame(width: 200, height: 40).flightSource("send").id("field")"##);
    let target = open_page(&format!("{HISTORY}\non clear() {{ rows = [1] }}"));
    draw(source, 0.);
    draw(target, 0.);
    let deck = Deck::open();
    let field = named(source, "field");
    let conceals = || list(&[int(source as usize), int(field as usize)]);
    let (serial, _) = deck.launch("send", 0., false, None, conceals(), &[source, target]).unwrap();
    assert_eq!(deck.conceal(source, 0.), (1, vec![], vec![field]));
    assert_eq!(deck.conceal(target, 0.), (0, vec![], vec![]));
    let give = |picture| deck.tell(&[text("picture"), int(serial as usize), int(picture)]).unwrap().summary().pictures;
    assert_eq!([give(7), give(8)], [[7], [7]], "a flight has one picture");

    send(target, 0.1, "append");
    let (row, photo) = (named(target, "row2"), named(target, "photo2"));
    let landed = Summary { next: 0.1 + 0.05, landed: vec![serial], pictures: vec![7], ..REST };
    assert!(deck.catch(target, 0.1, PLAIN).ends_with(&caught(true, &[row], &[(photo, "peer:2", [40., 20.])])));
    assert_eq!(deck.summary(), landed);
    assert!(deck.catch(target, 0.1, PLAIN).ends_with(&caught(false, &[], &[])));
    assert_eq!(deck.conceal(source, 0.1), (0, vec![], vec![field]));
    send(target, 0.12, "clear");
    let left = Summary { next: 0.1 + 0.05, pictures: vec![7], ..REST };
    assert!(deck.catch(target, 0.12, PLAIN).ends_with(&caught(true, &[], &[])), "a target that left ends its flight");
    assert_eq!(deck.summary(), left);
    assert_eq!(deck.conceal(source, 0.12), (1, vec![], vec![]));
    assert!(seen(target, &[text("standIns"), int(deck.0 as usize), num(0.12)]).unwrap().is_over());
    assert_eq!(deck.step(0.12, &[target]).1, REST, "a photo that left lets the snapshot go");

    deck.launch("send", 1., true, Some(8), conceals(), &[]).unwrap();
    let mut left = deck.tell(&[text("cancel"), text("send"), NO.to_vec(), num(1.1)]).unwrap();
    assert_eq!(left.summary(), Summary { next: 1.1 + 0.3, parks: true, pictures: vec![8], ..REST }, "the picture drops first");
    let mut parked = deck.asks("parked", num(1.2));
    assert_eq!((parked.u32(), [(); 9].map(|()| parked.f64())[8], parked.take()), (8, 1.2 - 1.1, [1, 1]));
    assert_eq!(deck.step(1.5, &[]).1, REST);
    assert!(crate::free(source) && crate::free(target));
}

#[test]
fn a_page_that_closes_takes_its_stand_ins_along() {
    let page = open_page(HISTORY);
    draw(page, 0.);
    let deck = Deck::open();
    deck.launch("send", 0., false, Some(42), NULL.to_vec(), &[page]).unwrap();
    send(page, 0.1, "append");
    deck.catch(page, 0.1, PLAIN);
    assert!(crate::free(page));
    assert_eq!(deck.step(0.31, &[page]), (true, REST));
    deck.launch("send", 1., true, Some(43), NULL.to_vec(), &[]).unwrap();
    assert_eq!(deck.tell(&[text("end")]).unwrap().summary(), REST);
    assert!(deck.asks("parked", num(1.)).is_over());
}

#[test]
fn a_flight_deck_refuses_what_it_does_not_know() {
    let page = open_page(HISTORY);
    draw(page, 0.);
    let deck = Deck::open();
    let catch = |deck: u64, placement: &[f64]| {
        let placement = list(&placement.iter().map(|&n| num(n)).collect::<Vec<_>>());
        ask(page, &[text("catch"), int(deck as usize), num(0.), num(0.), placement, list(&[0, 0, 400, 300].map(int))])
    };
    assert!(catch(deck.0, &PLAIN).is_some());
    assert!(catch(deck.0, &PLAIN[..5]).is_none());
    assert!(catch(page, &PLAIN).is_none(), "a page is no deck");
    assert!(deck.launch("", 0., false, None, NULL.to_vec(), &[]).is_none());
    assert!(deck.tell(&[text("launch"), num(0.), text("send")]).is_none());
    assert!(deck.tell(&[text("land")]).is_none() && seen(deck.0, &[text("land")]).is_none());
    assert!(ask(0, &[text("flightDecks")]).is_none());
    let gone = deck.0;
    drop(deck);
    assert!(catch(gone, &PLAIN).is_none());
    assert!(crate::free(page));
}

fn heard(page: u64) -> String {
    with_page_snapshot(page, |s| s.session.values().text(s.session.state()[1]).unwrap()).unwrap()
}

fn landing_on(views: &str, handlers: &str) -> (u64, Deck) {
    let page = open_page(&format!(
        "state on = false\nstate heard = \"\"\non turn() {{ on = !on }}\n{handlers}\nZStack(alignment: .topLeading) {{ {views} }}.frame(width: 400, height: 300, alignment: .topLeading)"
    ));
    draw(page, 0.);
    (page, Deck::open())
}

impl Deck {
    fn send_to(&self, page: u64, id: &str) -> u64 {
        self.launch(id, 0., false, None, NULL.to_vec(), &[page]).unwrap().0
    }
}

#[test]
fn a_target_inside_another_one_flies_on_its_own() {
    let views = r#"if on {
        ZStack { Rect().frame(width: 20, height: 20).flightTarget("photo", hold: 0.2).id("photo") }
            .frame(width: 60, height: 40).flightTarget("row", hold: 0.3).id("row")
    }"#;
    for names in [["row", "photo"], ["photo", "row"]] {
        let (page, deck) = landing_on(views, "");
        let serials = names.map(|name| deck.send_to(page, name));
        send(page, 0.1, "turn");
        assert!(deck.catch(page, 0.1, PLAIN).ends_with(&caught(true, &names.map(|name| named(page, name)), &[])));
        assert_eq!(deck.summary(), Summary { next: 0.1 + 0.2, landed: serials.to_vec(), ..REST });
        deck.step(0.35, &[page]);
        assert_eq!(["row", "photo"].map(|name| deck.has("landing", name)), [true, false]);
        assert_eq!(deck.step(0.45, &[page]).1, REST);
        assert!(crate::free(page));
    }
}

#[test]
fn every_photo_of_an_album_shows_its_part_of_the_snapshot() {
    let views = r#"if on { HStack(spacing: 10) { for k in range(2) key k {
        ZStack { Image("peer:\(k)").frame(width: 60, height: 60).id("photo\(k)") }
            .frame(width: 60, height: 80).flightTarget("send", content: [0, 10, 60, 60], hold: 0.2, standIn: true)
    } } }"#;
    let (page, deck) = landing_on(views, "");
    deck.launch("send", 0., false, Some(42), NULL.to_vec(), &[page]).unwrap();
    send(page, 0.1, "turn");
    deck.catch(page, 0.1, PLAIN);
    deck.conceal(page, 0.1);
    draw(page, 0.1);
    let shown = ["photo0", "photo1"].map(|name| cover(page, named(page, name)).unwrap().1);
    let part = |x| Frame { x, y: 0., width: 60. / 130., height: 1. };
    assert_eq!(shown, [part(0.), part(70. / 130.)]);
    let photos = ["photo0", "photo1"].map(|name| named(page, name));
    let targets = with_page_snapshot(page, |s| {
        let items = s.session.instances();
        photos.map(|id| {
            let at = items.iter().find(|item| item.identity.0 == id).unwrap().parent.unwrap();
            int(items[at as usize].identity.0 as usize)
        })
    }).unwrap();
    for (serials, expected) in [([1, 1], shown), ([1, 2], [Frame { x: 0., y: 0., width: 1., height: 1. }; 2])] {
        let mut answer = seen(page, &[text("flightCovers"), list(&targets), list(&serials.map(int))]).unwrap();
        let mut actual = [None; 2];
        while !answer.is_over() {
            let index = answer.u32() as usize;
            let length = answer.u32() as usize;
            assert_eq!(&answer.0[answer.1..answer.1 + length], format!("peer:{index}").as_bytes());
            answer.1 += length;
            let at = answer.u32() as usize;
            assert_eq!(with_page_snapshot(page, |s| s.session.instances()[at].identity.0), Some(photos[index]));
            actual[index] = Some(Frame { x: answer.f64(), y: answer.f64(), width: answer.f64(), height: answer.f64() });
        }
        assert_eq!(actual, expected.map(Some));
    }
    assert!(crate::free(page));
}

#[test]
fn a_flight_goes_only_to_the_new_row_of_a_long_list() {
    let page = open_page(
        r#"state rows = range(1, 61)
        state heard = ""
        ScrollView(anchor: .bottom) { LazyVStack(spacing: 10) { for k in rows key k {
            Rect().frame(width: 120, height: 30).flightTarget("send").onFlight { heard += "\(k) " }.id("row\(k)")
        } } }.frame(width: 400, height: 300)
        on early() { rows = range(1, 59) + [101, 59, 60] }
        on late() { rows = range(1, 59) + [101, 59, 102, 60] }"#,
    );
    draw(page, 0.);
    send(page, 1., "early");
    let deck = Deck::open();
    deck.launch("send", 2., false, None, NULL.to_vec(), &[page]).unwrap();
    assert!(deck.catch(page, 2., PLAIN).ends_with(&caught(false, &[], &[])));
    send(page, 2.1, "late");
    assert!(deck.catch(page, 2.1, PLAIN).ends_with(&caught(true, &[named(page, "row102")], &[])));
    draw(page, 2.1);
    assert!(deck.catch(page, 2.1, PLAIN).ends_with(&caught(false, &[], &[])));
    assert_eq!(heard(page), "102 ");
    assert!(crate::free(page));
}

#[test]
fn a_row_hears_of_the_target_in_its_component_once() {
    let views = r#"for k in rows key k { HStack { Mark(k: k) }.onFlight { heard += "\(k):\(landing.tw) " } }"#;
    let handlers = r#"state rows = [1]
        component Mark(k) { HStack { Rect().frame(width: 20, height: 20).flightTarget("send").id("mark\(k)") } }
        on append() { rows.append(2) emit("appended") }"#;
    let (page, deck) = landing_on(views, handlers);
    deck.send_to(page, "send");
    send(page, 0.1, "append");
    let reply = deck.catch(page, 0.1, PLAIN);
    assert!(reply.ends_with(&caught(true, &[named(page, "mark2")], &[])));
    assert!(!String::from_utf8_lossy(&reply).contains("appended"), "the last event is not told again");
    draw(page, 0.1);
    assert!(deck.catch(page, 0.1, PLAIN).ends_with(&caught(false, &[], &[])));
    assert_eq!(heard(page), "2:20 ");
    assert!(crate::free(page));
}

#[test]
fn a_flight_ends_with_a_target_that_goes_or_is_protected_as_it_lands() {
    for view in [
        r#"if heard == "" { TARGET }"#,
        r#"ZStack { TARGET }.preventsCapture(heard != "")"#,
    ] {
        let target = r#"Rect().frame(width: 20, height: 20).flightTarget("send", hold: 0.2).onFlight { heard = "landed" }"#;
        let (page, deck) = landing_on(&format!("if on {{ {} }}", view.replace("TARGET", target)), "");
        deck.send_to(page, "send");
        send(page, 0.1, "turn");
        assert!(deck.catch(page, 0.1, PLAIN).ends_with(&caught(true, &[], &[])), "{view}");
        assert_eq!((heard(page).as_str(), deck.summary()), ("landed", REST), "{view}");
        assert!(crate::free(page));
    }
}

#[test]
fn a_target_that_is_protected_in_the_air_guards_its_page() {
    let view = r##"if on { ZStack { Rect().fill("#ff0000").frame(width: 20, height: 20).flightTarget("send", hold: 0.5).id("row") }.preventsCapture(locked) }"##;
    let (page, deck) = landing_on(view, "state locked = false\non lock() { locked = true }");
    let serial = deck.send_to(page, "send");
    send(page, 0.1, "turn");
    deck.catch(page, 0.1, PLAIN);
    let row = named(page, "row");
    assert_eq!(deck.conceal(page, 0.1), (1, vec![row], vec![]));
    draw(page, 0.1);
    let guards = || with_page_snapshot(page, |s| s.display.drawing().map(|scene| (scene.airborne > 0, scene.guarded))).unwrap();
    assert_eq!(guards(), Some((true, false)));
    send(page, 0.2, "lock");
    deck.catch(page, 0.2, PLAIN);
    deck.conceal(page, 0.2);
    draw(page, 0.2);
    assert_eq!((deck.summary().landed, guards()), (vec![serial], Some((true, true))));
    assert!(crate::free(page));
}

#[test]
fn a_target_without_a_hold_is_back_after_one_frame() {
    let (page, deck) = landing_on(r#"if on { Rect().frame(width: 20, height: 20).flightTarget("send", hold: 0).id("row") }"#, "");
    let serial = deck.send_to(page, "send");
    send(page, 0.1, "turn");
    deck.catch(page, 0.1, PLAIN);
    assert_eq!(deck.summary(), Summary { next: 0.1, landed: vec![serial], ..REST });
    assert_eq!(deck.conceal(page, 0.1), (1, vec![named(page, "row")], vec![]));
    assert_eq!(deck.step(0.12, &[page]).1, REST);
    assert!(crate::free(page));
}

#[test]
fn a_photo_is_asked_for_by_the_name_it_has_now() {
    let views = r#"if on { ZStack { Image(photo).frame(width: 50, height: 40).id("photo") }.flightTarget("send", hold: 0.2, standIn: true) }"#;
    let (page, deck) = landing_on(views, "state photo = \"peer:a\"\non rename() { photo = \"tick\" }\non clear() { photo = \"\" }");
    deck.launch("send", 0., false, Some(42), NULL.to_vec(), &[page]).unwrap();
    send(page, 0.1, "turn");
    let photo = named(page, "photo");
    let asked = || seen(page, &[text("standIns"), int(deck.0 as usize), num(0.2)]).unwrap().photos();
    deck.catch(page, 0.1, PLAIN);
    for (handler, name) in [(None, "peer:a"), (Some("rename"), "tick"), (Some("clear"), "")] {
        if let Some(handler) = handler {
            send(page, 0.2, handler);
        }
        assert_eq!(asked(), [(photo, name.to_owned(), [50., 40.])]);
    }
    let states = list(&[list(&[int(photo as usize), int(0)])]);
    seen(page, &[text("standIns"), int(deck.0 as usize), num(0.2), states]).unwrap();
    assert_eq!(deck.step(0.31, &[page]).1, REST, "a picture that is never loaded needs no cover");
    assert!(crate::free(page));
}

#[test]
fn a_source_that_is_gone_still_lands_and_the_next_view_in_its_place_is_seen() {
    let source = open_page(
        r##"state on = true
        on turn() { on = !on }
        ZStack { if on { Rect().fill("#ff0000").frame(width: 200, height: 40).flightSource("send").id("field") } }"##,
    );
    let (target, deck) = landing_on(r#"if on { Rect().frame(width: 20, height: 20).flightTarget("send", hold: 0.2).id("row") }"#, "");
    draw(source, 0.);
    let field = named(source, "field");
    let conceals = list(&[int(source as usize), int(field as usize)]);
    let (serial, _) = deck.launch("send", 0., false, None, conceals, &[source, target]).unwrap();
    let hidden = || with_page_snapshot(source, |s| s.display.drawing().unwrap().commands.len()).unwrap();
    let empty = {
        deck.conceal(source, 0.);
        draw(source, 0.);
        hidden()
    };
    send(source, 0.1, "turn");
    send(source, 0.2, "turn");
    assert_eq!(deck.conceal(source, 0.2).2, [field]);
    draw(source, 0.2);
    assert!(named(source, "field") != field && hidden() > empty);
    assert!(crate::free(source));
    send(target, 0.3, "turn");
    assert!(deck.catch(target, 0.3, PLAIN).ends_with(&caught(true, &[named(target, "row")], &[])));
    assert_eq!(deck.summary(), Summary { next: 0.3 + 0.2, landed: vec![serial], ..REST });
    assert_eq!(deck.step(0.51, &[target]).1, REST);
    assert!(crate::free(target));
}

#[test]
fn every_window_has_its_own_flights() {
    let view = r#"if on { Rect().frame(width: 20, height: 20).flightTarget("send", hold: 0.2) }"#;
    let ((first, deck), (second, other)) = (landing_on(view, ""), landing_on(view, ""));
    let serial = deck.send_to(first, "send");
    assert!(deck.has("pending", "send") && !other.has("pending", "send"));
    for page in [first, second] {
        send(page, 0.1, "turn");
    }
    assert!(other.catch(second, 0.1, PLAIN).ends_with(&caught(false, &[], &[])));
    deck.catch(first, 0.1, PLAIN);
    assert_eq!((deck.summary().landed, other.summary()), (vec![serial], REST));
    assert!(crate::free(first) && crate::free(second));
}

#[test]
fn a_flight_keeps_its_distance_in_a_page_from_right_to_left() {
    let page = open_page(HISTORY);
    let show = |now| {
        let surface = list(&[int(400), int(300), num(now), int(1), int(1), int(2), int(1), int(1)]);
        ask(page, &[text("render"), surface, list(&[])]).unwrap();
    };
    show(0.);
    let deck = Deck::open();
    deck.send_to(page, "send");
    ask(page, &[text("send"), num(0.1), list(&[int(1), text("append"), list(&[])])]).unwrap();
    show(0.1);
    deck.catch(page, 0.1, PLAIN);
    assert_eq!(heard(page), "-330 0.1");
    assert!(crate::free(page));
}

#[test]
fn the_app_hears_a_call_once_while_a_view_flies() {
    let view = r#"if on { Rect().frame(width: 20, height: 20).flightTarget("send", hold: 0.5).onFlight { emit("landed") } }"#;
    let (page, deck) = landing_on(view, r#"on tell() { emit("told") }"#);
    let calls = |reply: Vec<u8>| ["told", "landed"].map(|call| reply.windows(call.len()).filter(|part| *part == call.as_bytes()).count());
    let tell = |now| calls(ask(page, &[text("send"), num(now), list(&[int(1), text("tell"), list(&[])])]).unwrap());
    let caught = |now| calls(deck.catch(page, now, PLAIN));
    assert_eq!((tell(0.), caught(0.)), ([1, 0], [0, 0]));
    deck.send_to(page, "send");
    assert_eq!((tell(0.), caught(0.)), ([1, 0], [0, 0]));
    send(page, 0.1, "turn");
    assert_eq!([caught(0.1), caught(0.1)], [[0, 1], [0, 0]]);
    assert_eq!((tell(0.2), caught(0.2)), ([1, 0], [0, 0]));
    assert!(crate::free(page));
}

#[test]
fn window_flights_keep_their_targets_snapshots_and_source_until_the_last_landing() {
    let page = open_page(HISTORY);
    draw(page, 7.);
    let deck = Deck::open();
    let rect = list(&[0, 0, 10, 10].map(int));
    let visible = list(&[0, 0, 400, 300].map(int));
    let launch = |window, name: &str, source: Vec<u8>, parked: &[u8]| {
        let mut reply = deck.tell(&[
            text("launch"), num(7.), int(window), text(name), rect.clone(), num(0.), num(1.),
            YES.to_vec(), parked.to_vec(), source, list(&[int(page as usize)]),
        ]).unwrap();
        let serial = reply.u64();
        assert_eq!(reply.f64(), 1.);
        let ghost = format!("loom.flight:{serial}");
        assert_eq!(reply.u32() as usize, ghost.len());
        assert_eq!(&reply.0[reply.1..], ghost.as_bytes());
        serial
    };
    let has = |phase: &str, window, name: &str| seen(deck.0, &[text(phase), int(window), text(name)]).unwrap().take() == [1];
    let overlay = |window| seen(deck.0, &[text("parked"), text("window"), int(window)]).unwrap().take() == [1];
    let picture = |name: &str| seen(deck.0, &[text("picture"), text("window"), text(name)]).map(|mut r| r.u64());
    let finish = |serial, target| deck.tell(&[text("cancel"), int(serial as usize), target]).map(|mut r| r.take() == [1]);
    let deliver = |serial, window, now| ask(page, &[
        text("flight"), int(deck.0 as usize), int(window), int(serial as usize), num(now),
        rect.clone(), rect.clone(), list(&[]), visible.clone(),
    ]);
    let first = launch(10, "send", int(303), NO);
    let ghost = format!("loom.flight:{first}");
    assert!(has("pending", 10, "send") && !has("pending", 11, "send") && !has("pending", 10, "other"));
    assert!(!overlay(10) && !has("landing", 10, "send"));
    assert_eq!(picture(&ghost), Some(first));
    for invalid in ["loom.flight:99", "loom.flight:", "1"] {
        assert_eq!(picture(invalid), None);
    }
    let other = launch(11, "send", int(303), YES);
    assert_ne!(first, other);
    let plain = launch(10, "plain", NULL.to_vec(), NO);
    assert!(overlay(11) && !overlay(10));
    assert_eq!(finish(plain, NULL.to_vec()), Some(false));
    assert!(deliver(first, 11, 7.).is_none());
    assert_eq!(deliver(first, 10, 7.).unwrap().last(), Some(&0));
    assert_eq!(deliver(other, 11, 8.).unwrap().last(), Some(&2));
    assert_eq!(finish(other, NULL.to_vec()), Some(false));
    assert!(!overlay(11));
    send(page, 7.1, "append");
    let row = named(page, "row2");
    let mut receipt = Writer(vec![3]);
    receipt.count(1).unwrap();
    receipt.u64(row).unwrap();
    receipt.floats(&[0.2, 1.2]).unwrap();
    assert!(deliver(first, 10, 7.1).unwrap().ends_with(&receipt.0));
    assert!(has("landing", 10, "send") && overlay(10) && !has("pending", 10, "send") && !has("landing", 11, "send"));
    assert!(deliver(first, 10, 7.2).is_none());
    assert_eq!(picture(&ghost), Some(first));
    assert_eq!(finish(first, int(row as usize)), Some(true));
    assert_eq!(finish(first, int(row as usize)), None);
    assert_eq!(picture(&ghost), None);
    assert_eq!(deck.summary(), REST);
    assert!(crate::free(page));
}

#[test]
fn a_window_flight_does_not_export_a_hidden_or_protected_target() {
    let page = open_page(r#"
        VStack {
            Rect().frame(height: 20).flightTarget("send").id("shown")
            Rect().frame(height: 20).flightTarget("send").hidden(true)
            Rect().frame(height: 20).flightTarget("send").preventsCapture(true)
        }
    "#);
    draw(page, 7.);
    let mut mounted = seen(page, &[text("flightKnown"), text("send"), text("mount")]).unwrap();
    assert_eq!(mounted.u64(), named(page, "shown"));
    assert!(mounted.is_over());
    assert!(crate::free(page));
}

#[test]
fn a_concealed_source_shows_after_its_last_window_flight_and_target() {
    let page = open_page(r#"
        VStack {
            Rect().frame(width: 5, height: 5).flightTarget("send").id("left")
            Rect().frame(width: 5, height: 5).flightTarget("send").id("right")
        }
    "#);
    draw(page, 7.);
    let deck = Deck::open();
    let rect = list(&[0, 0, 10, 10].map(int));
    let launch = |id: &str, source| {
        deck.tell(&[
            text("launch"), num(7.), int(10), text(id), rect.clone(), num(0.), num(1.),
            NO.to_vec(), NO.to_vec(), source, list(&[]),
        ]).unwrap().u64() as usize
    };
    let finish = |serial, target| deck.tell(&[text("cancel"), int(serial), target]).unwrap().take() == [1];
    let first = launch("send", int(303));
    let second = launch("copy", int(303));
    let plain = launch("plain", NULL.to_vec());
    assert!(!finish(plain, NULL.to_vec()));
    assert!(!finish(second, NULL.to_vec()));
    ask(page, &[
        text("flight"), int(deck.0 as usize), int(10), int(first), num(7.),
        rect.clone(), rect, list(&[]), list(&[0, 0, 400, 300].map(int)),
    ]).unwrap();
    assert_eq!(deck.summary().landed, vec![first as u64]);
    assert!(!finish(first, int(named(page, "left") as usize)));
    assert!(finish(first, int(named(page, "right") as usize)));
    assert_eq!(deck.summary(), REST);
    assert!(crate::free(page));
}

#[test]
fn a_window_launch_waits_at_least_a_moment() {
    use loom_runtime::page::flights::visible;
    let deck = Deck::open();
    let mut frame = Frame { x: 0., y: 0., width: 10., height: 10. };
    assert!(visible(frame));
    for (timeout, expected) in [(1., 1.), (0., 0.05)] {
        let mut reply = deck.tell(&[
            text("launch"), num(7.), int(10), text("send"), list(&[0, 0, 10, 10].map(int)),
            num(0.), num(timeout), NO.to_vec(), NO.to_vec(), NULL.to_vec(), list(&[]),
        ]).unwrap();
        reply.u64();
        assert_eq!(reply.f64(), expected);
    }
    frame.height = 0.;
    assert!(!visible(frame));
}

#[test]
fn a_window_source_is_the_root_or_the_first_rendered_match() {
    let page = open_page(r#"
        state got = []
        VStack {
            Rect().frame(width: 10, height: 10).flightSource("send").hidden(true)
            Rect().frame(width: 10, height: 10).flightSource("send").id("first")
            Rect().frame(width: 10, height: 10).flightSource("send").id("second")
        }.flightSource("page")
    "#);
    ask(page, &[text("render"), list(&[200, 300, 7, 1, 1, 0, 1, 0].map(int)), list(&[])]).unwrap();
    let source = |name| {
        let mut reply = seen(page, &[text("flightSource"), text(name), text("mount")])?;
        reply.take::<32>();
        let identity = reply.u64();
        assert!(reply.is_over());
        Some(identity)
    };
    let root = with_page_snapshot(page, |s| s.session.instances()[0].identity.0).unwrap();
    assert_eq!(source("page"), Some(root));
    assert_eq!(source("send"), Some(named(page, "first")));
    assert_eq!(source("none"), None);
    assert!(crate::free(page));
}

#[test]
fn a_window_flight_needs_a_visible_source_and_reports_both_targets() {
    let page = open_page(r#"
        state got = []
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 20, height: 10).hidden(true).flightSource("send")
            Rect().frame(width: 20, height: 10).margin(leading: 4, top: 6).flightSource("send").id("shown")
            Rect().frame(width: 0, height: 10).flightSource("empty")
            Rect().frame(width: 20, height: 10).flightTarget("receive").onFlight { got.append("row") }
            Rect().frame(width: 20, height: 10).flightTarget("receive")
        }.fillWidth().fillHeight()
    "#);
    ask(page, &[text("render"), list(&[200, 300, 7, 1, 1, 0, 1, 0].map(int)), list(&[])]).unwrap();
    let source = |name| seen(page, &[text("flightSource"), text(name), text("mount")]);
    let mut prepared = source("send").unwrap();
    assert_eq!([(); 4].map(|_| prepared.f64()), [4., 6., 20., 10.]);
    assert_eq!(prepared.u64(), named(page, "shown"));
    assert!(prepared.is_over());
    assert!(source("empty").is_none() && source("missing").is_none());
    let deck = Deck::open();
    let rect = list(&[0, 0, 10, 10].map(int));
    let serial = deck.tell(&[
        text("launch"), num(7.), int(10), text("receive"), rect.clone(), num(0.), num(1.),
        NO.to_vec(), NO.to_vec(), NULL.to_vec(), list(&[]),
    ]).unwrap().u64();
    let reply = ask(page, &[
        text("flight"), int(deck.0 as usize), int(10), int(serial as usize), num(7.),
        rect.clone(), rect, list(&[]), list(&[0, 0, 200, 300].map(int)),
    ]).unwrap();
    assert_eq!(&reply[reply.len() - 53..][..5], &[3, 2, 0, 0, 0]);
    assert_eq!(ask(page, &[text("read"), int(0)]).unwrap(), list(&[text("row")]));
    assert!(crate::free(page));
}

#[test]
fn only_new_whole_targets_catch_a_window_flight() {
    let page = open_page(r#"
        state got = []
        state fresh = false
        state top = 81
        state height = 20
        state removed = false
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 50, height: 20).flightTarget("send").id("old")
            if fresh {
                Rect().frame(width: 50, height: 20).flightTarget("send").onFlight { got.append("a") }
                if !removed { Rect().frame(width: 50, height: height).margin(top: top).flightTarget("send").onFlight { got.append("b") } }
                Rect().frame(width: 50, height: 20).hidden(true).flightTarget("send").onFlight { got.append("hidden") }
            }
            Rect().frame(width: 50, height: 20).flightTarget("other").onFlight { got.append("other") }
        }.fillWidth().fillHeight()
    "#);
    let deck = Deck::open();
    let rect = list(&[0, 0, 10, 10].map(int));
    let launch = |pages: &[Vec<u8>]| deck.tell(&[
        text("launch"), num(7.), int(10), text("send"), rect.clone(), num(0.), num(1.),
        NO.to_vec(), NO.to_vec(), NULL.to_vec(), list(pages),
    ]).unwrap().u64();
    let deliver = |serial| ask(page, &[
        text("flight"), int(deck.0 as usize), int(10), int(serial as usize), num(7.),
        rect.clone(), rect.clone(), list(&[]), list(&[0, 0, 50, 100].map(int)),
    ]).unwrap();
    let render = || ask(page, &[text("render"), list(&[200, 300, 7, 1, 1, 0, 1, 0].map(int)), list(&[])]).unwrap();
    let got = || ask(page, &[text("read"), int(0)]).unwrap();
    render();
    let silent = deliver(launch(&[]));
    assert_eq!(&silent[silent.len() - 29..][..5], &[3, 1, 0, 0, 0]);
    assert_eq!(got(), list(&[]));
    let attempts = [(); 4].map(|_| launch(&[int(page as usize)]));
    let set = |slot, value| ask(page, &[text("send"), num(7.), list(&[int(0), int(slot), value])]).unwrap();
    let catch = |serial| {
        set(0, list(&[]));
        render();
        deliver(serial);
        got()
    };
    set(1, YES.to_vec());
    assert_eq!(catch(attempts[0]), list(&[text("a"), text("b")]));
    assert_eq!(seen(page, &[text("flightKnown"), text("send")]).unwrap().0.len(), 4 * 8);
    set(2, int(82));
    assert_eq!(catch(attempts[1]), list(&[]));
    set(2, int(30));
    set(3, int(0));
    assert_eq!(catch(attempts[2]), list(&[]));
    set(4, YES.to_vec());
    assert_eq!(catch(attempts[3]), list(&[text("a")]));
    assert!(crate::free(page));
}

#[test]
fn window_landings_project_frames_snapshots_and_anchors_into_each_target() {
    use loom_runtime::model::Value;

    let single = r#"
        state got = []
        ZStack(alignment: .topLeading) { Rect().frame(width: 5, height: 5).flightTarget("send", hold: 0.5).onFlight { got = landing } }.fillWidth().fillHeight()
    "#;
    let pair = r#"
        state got = []
        ZStack(alignment: .topLeading) {
            ZStack { Rect().frame(width: 40, height: 30).flightTarget("send", content: [4, 5, 20, 10]) }.frame(width: 40, height: 30).margin(leading: 100, top: 50).onFlight { got.append(landing) }
            Rect().frame(width: 40, height: 30).margin(leading: 100, top: 90).flightTarget("send").onFlight { got.append(landing) }
        }.fillWidth().fillHeight()
    "#;
    let deck = Deck::open();
    for (layout, frame, snapshot, anchor, radius, timeout) in [
        (single, [0, 0, 10, 10], [10, 20, 10, 10], [11, 22], 0., 2.),
        (single, [0, 0, 10, 10], [9, 19, 12, 12], [11, 22], 0., 2.),
        (pair, [10, 200, 60, 20], [8, 198, 64, 24], [20, 205], 6., 1.),
    ] {
        let page = open_page(layout);
        ask(page, &[text("render"), list(&[200, 300, 7, 1, 1, 0, 1, 0].map(int)), list(&[])]).unwrap();
        let serial = deck.tell(&[
            text("launch"), num(7.), int(10), text("send"), list(&frame.map(int)), num(radius), num(timeout),
            NO.to_vec(), NO.to_vec(), NULL.to_vec(), list(&[]),
        ]).unwrap().u64();
        let source = if layout == single { [10, 20, 10, 10] } else { frame };
        let reply = ask(page, &[
            text("flight"), int(deck.0 as usize), int(10), int(serial as usize), num(7.),
            list(&source.map(int)), list(&snapshot.map(int)), list(&[list(&[text("text"), int(anchor[0]), int(anchor[1])])]),
            list(&[0, 0, 200, 300].map(int)),
        ]).unwrap();
        if layout == single {
            let start = reply.len() - 29;
            let mut receipt = Reply(reply, start);
            assert_eq!(receipt.take(), [3]);
            assert_eq!(receipt.u32(), 1);
            receipt.u64();
            assert_eq!(receipt.f64(), 0.5);
            assert_eq!(7. + receipt.f64(), 9.5);
            assert!(receipt.is_over());
        }
        with_page_snapshot(page, |s| {
            let values = s.session.values();
            let fields = |value| {
                let Value::Record(id) = value else { panic!("expected a record, got {value:?}") };
                values.record(id).unwrap()
            };
            let field = |record, name: &str| {
                let (names, items) = fields(record);
                items[names.iter().position(|&key| values.string(key).unwrap() == name).unwrap()]
            };
            let numbers = |record| ["x", "y", "w", "h"].map(|key| values.double(field(record, key)).unwrap());
            let check_box = |record, expected| {
                assert_eq!(fields(record).0.len(), 4);
                assert_eq!(numbers(record), expected);
            };
            let got = s.session.state()[0];
            let landing = if layout == single {
                assert_eq!(numbers(got), [10., 20., 10., 10.]);
                check_box(field(got, "snapshot"), snapshot.map(|n| n as f64));
                got
            } else {
                let Value::List(id) = got else { panic!() };
                let [first, last] = values.list(id).unwrap() else { panic!() };
                check_box(field(*first, "content"), [4., 5., 20., 10.]);
                assert_eq!(numbers(*last), [-90., 110., 60., 20.]);
                assert_eq!(["since", "r", "tw", "th"].map(|key| values.double(field(*last, key)).unwrap()), [7., 6., 40., 30.]);
                assert_eq!(field(*last, "ghost"), Value::Null);
                check_box(field(*last, "snapshot"), [-92., 108., 64., 24.]);
                check_box(field(*last, "content"), [0., 0., 40., 30.]);
                check_box(field(*last, "union"), [0., -35., 40., 65.]);
                assert_eq!(field(*last, "count"), Value::Int(2));
                assert_eq!(field(*last, "index"), Value::Int(1));
                assert_eq!(values.text(field(*last, "id")).unwrap(), "send");
                *last
            };
            let anchors = field(landing, "anchors");
            assert_eq!(fields(anchors).0.len(), 1);
            let point = field(anchors, "text");
            assert_eq!(fields(point).0.len(), 2);
            let expected = if layout == single { [11., 22.] } else { [-80., 115.] };
            assert_eq!(["x", "y"].map(|key| values.double(field(point, key)).unwrap()), expected);
        }).unwrap();
        assert!(crate::free(page));
    }
}
