use super::{interaction, queries::query, stage::{Reply, Stage, packet}};
use loom_runtime::{access::{AccessHost, Told}, model::Frame, session::Input::{self, Bool, Int, Null, Text}};

const SHIFT: i64 = 1 << 17;

fn field(code: &str) -> Stage {
    let mut stage = Stage::open(&format!(r#"
        state code = "{code}"
        state name = ""
        state locked = false
        VStack(spacing: 0) {{
            CodeField(count: 4, code: $code).id("code").accessibilityLabel("Login code").disabled(locked)
                .onChange {{ emit("edit", newValue.kind, newValue.code) }}.onTap {{ emit("submit", code) }}
            TextField("Name", text: $name).id("name").frame(width: 200, height: 40)
        }}
        "#));
    stage.size = [300., 120.];
    stage.draw(0., &[]);
    stage
}

fn told(stage: &Stage, sensitive: bool) -> Vec<Told> {
    struct Reader(bool);
    impl AccessHost for Reader {
        fn reads_sensitive(&self) -> bool {
            self.0
        }
    }
    let [width, height] = stage.size;
    stage.page(|live| live.page.told(&Reader(sensitive), Frame { x: 0., y: 0., width, height }, &mut live.metrics).unwrap().unwrap())
}

impl Stage {
    pub(super) fn sent(&self, event: &[Input<'_>]) -> (u8, Vec<String>) {
        self.events([0., 0.], &[event])
    }

    fn focused(&self, name: &str) -> Vec<String> {
        self.sent(&[Int(16), Text(name), Int(0)]).1
    }

    fn key(&self, name: &str, flags: i64) -> Vec<String> {
        let (taken, mut heard) = self.sent(&[Int(11), Text(name), Null, Int(flags)]);
        if name == "tab" && taken & 1 == 0 {
            heard.extend(self.events([0., 0.], &[&[Int(5), Bool(flags & SHIFT == 0)], &[Int(19)]]).1);
        }
        heard
    }

    pub(super) fn typed_text(&self, text: &str) -> Vec<String> {
        self.sent(&[Int(12), Text(text)]).1
    }

    fn cells(&mut self) -> String {
        let time = self.time + 1.;
        self.draw(time, &[]);
        let data = query(self.id, &[Text("codeCells"), Text("code"), Input::Double(time + 1.)]).unwrap();
        data.iter().map(|&digit| if digit == u8::MAX { "_".to_owned() } else { digit.to_string() }).collect()
    }

    fn is_editing(&self) -> bool {
        !query(self.id, &[Text("editing")]).unwrap().is_empty()
    }

    fn has_keys(&self, name: &str) -> bool {
        let wanted = self.identity(name);
        self.page(|live| live.page.focused_identity().map(|id| id.0) == Some(wanted))
    }

    fn focused_cell(&self) -> usize {
        let data = query(self.id, &[Text("editing")]).unwrap();
        let [x, y, width, height] = Reply(&data[8 + 4 + 8..]).numbers::<4>();
        let place = self.look("code").frame;
        let left = ((place.width - 204.) / 2.).round() + 10.;
        let top = ((place.height - 40.) / 2.).round();
        let [across, down] = [x + width / 2. - place.x - left, y + height / 2. - place.y - top];
        assert!((0. ..40.).contains(&down) && across.rem_euclid(48.) < 40., "{across} {down}");
        (across / 48.) as usize
    }

    pub(super) fn click_cell(&self, cell: u32) {
        let place = self.look("code").frame;
        let width = 48. * f64::from(self.code().count) + 12.;
        let x = place.x + ((place.width - width) / 2.).round() + 30. + f64::from(cell) * 48.;
        let y = place.y + place.height / 2.;
        self.press([x, y]);
        self.sent(&[Int(16), Null, Input::Double(x), Input::Double(y), Int(1), Bool(false)]);
        self.release([x, y]);
    }
}

#[test]
fn a_locked_field_keeps_the_keyboard_and_its_digits() {
    let mut stage = field("12");
    stage.focused("code");
    assert!(stage.is_editing());
    stage.set("locked", Bool(true));
    assert_eq!(stage.cells(), "12__");
    assert_eq!(told(&stage, false).iter().take(5).map(|row| row.is_focused).collect::<Vec<_>>(), [false, false, false, true, false]);
    let mut heard = stage.typed_text("3");
    heard.extend(stage.key("backspace", 0));
    heard.extend(stage.sent(&[Int(13), Text("1234")]).1);
    heard.extend(stage.sent(&[Int(14), Text("9"), Int(1), Int(1)]).1);
    heard.extend(stage.sent(&[Int(12), Text("9"), Int(0), Int(2)]).1);
    assert_eq!(stage.cells(), "12__");
    assert_eq!(heard, Vec::<String>::new());
    stage.set("locked", Bool(false));
    assert_eq!(stage.cells(), "12__");
    assert_eq!(stage.typed_text("3"), ["edit type 123"]);
    stage.set("locked", Bool(true));
    assert_eq!(stage.cells(), "123_");
    stage.key("tab", 0);
    assert!(stage.is_editing() && stage.has_keys("name"));
}

#[test]
fn a_complete_code_is_submitted_after_its_field_lost_the_keyboard() {
    let mut stage = field("");
    stage.focused("code");
    assert!(stage.is_editing());
    stage.typed_text("123");
    assert_eq!(stage.cells(), "123_");
    assert_eq!(stage.typed_text("4"), ["edit type 1234", "submit 1234"]);
    stage.sent(&[Int(16), Int(-1)]);
    assert!(!stage.is_editing());
}

#[test]
fn typed_digits_follow_the_cells() {
    let mut stage = field("1234");
    stage.focused("code");
    assert!(stage.is_editing());
    stage.click_cell(1);
    let mut heard = stage.typed_text("٩");
    heard.extend(stage.key("backspace", 0));
    heard.extend(stage.key("tab", 0));
    heard.extend(stage.key("backspace", 0));
    assert_eq!(stage.cells(), "19_4");
    assert_eq!(stage.focused_cell(), 1);
    heard.extend(stage.key("tab", SHIFT));
    assert_eq!(stage.focused_cell(), 0);
    assert_eq!(heard, ["edit type 1934", "edit delete 194"]);
    let submitted: Vec<_> = stage.typed_text("12341234").into_iter().filter(|event| event.starts_with("submit")).collect();
    assert_eq!(stage.cells(), "1234");
    assert_eq!(submitted, ["submit 1234"]);
}

type Row = (u32, u32, [f64; 4], String, String, String, bool, u32);

fn rows(stage: &Stage, sensitive: bool) -> Vec<Row> {
    told(stage, sensitive).into_iter().map(|row| {
        let Frame { x, y, width, height } = row.frame;
        (row.part, row.role as u32, [x, y, width, height], row.label, row.value, row.help, row.is_enabled, row.allowed.0)
    }).collect()
}

#[test]
fn a_screen_reader_reads_and_takes_the_cells() {
    use loom_runtime::access::Allowed;
    let mut secret = Stage::open(r#"VStack { CodeField(count: 4).secretField("code") }"#);
    secret.size = [300., 120.];
    secret.draw(0., &[]);
    let set = |stage: &Stage, text: &str| {
        query(stage.id, &[Text("secretField"), Text("code"), Text(text)]).unwrap();
    };
    set(&secret, "1234");
    let cells = told(&secret, false);
    assert_eq!(cells.iter().map(|row| row.label.as_str()).collect::<Vec<_>>(), ["", "Digit 1 of 4", "Digit 2 of 4", "Digit 3 of 4", "Digit 4 of 4"]);
    assert_eq!(cells.iter().map(|row| row.value.as_str()).collect::<Vec<_>>(), ["", "", "", "", ""]);
    assert_eq!(cells.iter().map(|row| row.allowed.has(Allowed::FOCUS)).collect::<Vec<_>>(), [false, true, true, true, true]);
    for sensitive in [false, true] {
        let answers = ["", "12", "1234"].map(|typed| {
            set(&secret, typed);
            secret.draw(0., &[]);
            assert_eq!(secret.page(|live| live.page.secret_text("code")).as_deref(), Some(typed));
            rows(&secret, sensitive)
        });
        assert_eq!(answers[0].len(), 5);
        assert_eq!(answers[0], answers[1]);
        assert_eq!(answers[0], answers[2]);
        assert!(!format!("{:?}", answers[2]).contains("1234"));
    }
    let third = &told(&secret, false)[3];
    let revision = secret.page(|live| live.page.revision().unwrap());
    let data = packet(b"LPI1", &[
        Int(secret.page(|live| live.page.session().instances()[third.instance as usize].identity.0) as i64),
        Bool(false), Int(4), Null, Text(""), Int(0), Int(0), Int(300), Int(120), Int(0),
    ]);
    let answer = interaction::accessibility_action(secret.id, revision, third.part, 14, Some(&data));
    assert_eq!(answer.state, crate::DONE);
    assert!(crate::free(answer.id));
    secret.draw(1., &[]);
    assert_eq!(told(&secret, false).iter().map(|row| row.is_focused).collect::<Vec<_>>(), [false, false, false, true, false]);
    let mut plain = Stage::open("state code = \"1234\"\nVStack { CodeField(count: 4, text: $code) }");
    plain.size = [300., 120.];
    plain.draw(0., &[]);
    assert_eq!(told(&plain, false).into_iter().map(|row| row.value).filter(|value| !value.is_empty()).collect::<Vec<_>>(), ["1234", "1", "2", "3", "4"]);
}

#[test]
fn an_empty_write_wipes_every_field_of_a_secret_name_shown_or_not() {
    let mut stage = Stage::open(r#"
        state shown = 0
        VStack {
            TextField("First").secretField("pin").hidden(shown == 1 || shown == 3)
            TextField("Second").secretField("pin").hidden(shown >= 2)
        }
        "#);
    stage.size = [300., 120.];
    stage.draw(0., &[]);
    let write = |stage: &Stage, text: &str| {
        query(stage.id, &[Text("secretField"), Text("pin"), Text(text)]).unwrap();
    };
    let show = |stage: &mut Stage, shown: i64, time: f64| {
        stage.page(|live| {
            let event = loom_runtime::session::Event::Set(loom_runtime::model::SlotId(0), Int(shown));
            super::perform(live, live.surface, &[event], &[], super::Output::Advance).unwrap();
        });
        stage.draw(time, &[]);
    };
    let read = |stage: &Stage| stage.page(|live| live.page.secret_text("pin"));
    write(&stage, "11");
    show(&mut stage, 1, 1.);
    write(&stage, "22");
    write(&stage, "");
    assert_eq!(read(&stage).map(|text| text.len()), Some(0));
    show(&mut stage, 2, 2.);
    assert_eq!(read(&stage).map(|text| text.len()), Some(0));
    write(&stage, "33");
    show(&mut stage, 3, 3.);
    write(&stage, "");
    show(&mut stage, 0, 4.);
    assert_eq!(read(&stage).map(|text| text.len()), Some(0));
}
