use crossterm::event::KeyEvent;

use crate::actions::{Action, Ask, HandsBack, Row};
use crate::keys;
use crate::shell::{Command, Workbench, LOG_LINES};

const LIMIT: usize = 4;
const FIRST_SIZE: (u16, u16) = (24, 80);

pub(crate) const SHELL: Action = Action {
    key: 't',
    workbench: Workbench::Devices,
    row: Row::Node,
    name: "shell",
    flags: &[],
    hint: "type in the terminal",
    ask: Ask::No,
    sudo: false,
    hands_back: HandsBack::Nothing,
    login: true,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Closed {
    ShellEnded,
    Exit(i32),
    ByYou,
    Limit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum State {
    Connecting { typing: bool },
    Typing,
    Connected { up: usize },
    Closed { why: Closed, up: usize },
}

impl State {
    pub(crate) fn word(&self) -> String {
        match *self {
            State::Connecting { .. } => "connecting…".to_string(),
            State::Typing => "typing".to_string(),
            State::Connected { up: 0 } => "connected".to_string(),
            State::Closed { why, up: 0 } => match why {
                Closed::ShellEnded => "closed: the shell ended".to_string(),
                Closed::Exit(code) => format!("closed: exit {code}"),
                Closed::ByYou => "closed: by you".to_string(),
                Closed::Limit => "closed: the limit of four".to_string(),
            },
            State::Connected { up } | State::Closed { up, .. } => format!("{up} lines up"),
        }
    }

    pub(crate) fn marked(&self) -> bool {
        !matches!(self, State::Closed { .. })
    }

    pub(crate) fn typed(&self) -> bool {
        matches!(self, State::Connecting { typing: true } | State::Typing)
    }
}

pub(crate) struct Session {
    pub(crate) id: u64,
    pub(crate) device: String,
    pub(crate) state: State,
    pub(crate) screen: vt100::Parser,
    history: bool,
    left: u64,
    ended: u64,
}

impl Session {
    pub(crate) fn write(&self, key: KeyEvent) -> Option<Command> {
        let bytes = keys::bytes(key, self.screen.screen().application_cursor())?;
        Some(Command::TermWrite { id: self.id, bytes })
    }

    pub(crate) fn can_scroll(&self) -> bool {
        let (State::Connected { up } | State::Closed { up, .. }) = self.state else {
            return false;
        };
        up > 0 || self.history
    }
}

pub(crate) struct Sessions {
    list: Vec<Session>,
    next: u64,
    size: (u16, u16),
}

impl Sessions {
    pub(crate) fn new() -> Sessions {
        Sessions {
            list: Vec::new(),
            next: 0,
            size: FIRST_SIZE,
        }
    }

    pub(crate) fn size(&self) -> (u16, u16) {
        self.size
    }

    pub(crate) fn of(&self, device: &str) -> Option<&Session> {
        self.list.iter().find(|session| session.device == device)
    }

    pub(crate) fn typed(&self) -> Option<&Session> {
        self.list.iter().find(|session| session.state.typed())
    }

    pub(crate) fn live(&self) -> impl Iterator<Item = &Session> {
        self.list.iter().filter(|session| session.state.marked())
    }

    fn stamp(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    fn by_id(&mut self, id: u64) -> Option<&mut Session> {
        self.list.iter_mut().find(|session| session.id == id)
    }

    fn by_device(&mut self, device: &str) -> Option<&mut Session> {
        self.list
            .iter_mut()
            .find(|session| session.device == device)
    }

    pub(crate) fn resume(&mut self, device: &str) -> bool {
        let Some(session) = self.by_device(device) else {
            return false;
        };
        session.state = match session.state {
            State::Connecting { .. } => State::Connecting { typing: true },
            State::Connected { .. } => State::Typing,
            State::Typing | State::Closed { .. } => return false,
        };
        session.screen.screen_mut().set_scrollback(0);
        true
    }

    pub(crate) fn open(&mut self, device: &str) -> (u64, Option<(Command, String)>) {
        self.list.retain(|session| session.device != device);
        let limited = self.make_room();
        let id = self.stamp();
        let (rows, cols) = self.size;
        self.list.push(Session {
            id,
            device: device.to_string(),
            state: State::Connecting { typing: true },
            screen: vt100::Parser::new(rows, cols, LOG_LINES),
            history: false,
            left: id,
            ended: 0,
        });
        (id, limited)
    }

    fn make_room(&mut self) -> Option<(Command, String)> {
        if self.list.len() >= LIMIT {
            let closed_first = self
                .list
                .iter()
                .enumerate()
                .filter(|(_, session)| !session.state.marked())
                .min_by_key(|(_, session)| session.ended)
                .map(|(at, _)| at);
            if let Some(at) = closed_first {
                self.list.remove(at);
            }
        }
        if self.live().count() < LIMIT {
            return None;
        }
        let (id, name) = self
            .live()
            .filter(|session| !session.state.typed())
            .min_by_key(|session| session.left)
            .map(|session| (session.id, session.device.clone()))?;
        self.close(id, Closed::Limit).map(|command| (command, name))
    }

    pub(crate) fn leave(&mut self) {
        let left = self.stamp();
        let Some(session) = self.list.iter_mut().find(|session| session.state.typed()) else {
            return;
        };
        session.state = match session.state {
            State::Connecting { .. } => State::Connecting { typing: false },
            _ => State::Connected { up: 0 },
        };
        session.left = left;
    }

    pub(crate) fn scroll(&mut self, device: &str, up: bool, rows: usize) -> bool {
        let Some(session) = self.by_device(device) else {
            return false;
        };
        let (State::Connected { up: shown } | State::Closed { up: shown, .. }) = &mut session.state
        else {
            return false;
        };
        let before = *shown;
        let wanted = if up {
            *shown + rows
        } else {
            shown.saturating_sub(rows)
        };
        session.screen.screen_mut().set_scrollback(wanted);
        *shown = session.screen.screen().scrollback();
        *shown != before
    }

    fn end(&mut self, id: u64, why: Closed) -> bool {
        let ended = self.stamp();
        let Some(session) = self.by_id(id).filter(|session| session.state.marked()) else {
            return false;
        };
        let up = match session.state {
            State::Connected { up } => up,
            _ => 0,
        };
        session.state = State::Closed { why, up };
        session.ended = ended;
        true
    }

    pub(crate) fn close(&mut self, id: u64, why: Closed) -> Option<Command> {
        self.end(id, why).then_some(Command::TermClose(id))
    }

    pub(crate) fn close_live(&mut self) -> Vec<Command> {
        let ids: Vec<u64> = self.live().map(|session| session.id).collect();
        ids.into_iter()
            .filter_map(|id| self.close(id, Closed::ByYou))
            .collect()
    }

    pub(crate) fn output(&mut self, id: u64, bytes: &[u8]) {
        let Some(session) = self.by_id(id) else {
            return;
        };
        session.screen.process(bytes);
        let screen = session.screen.screen_mut();
        let shown = screen.scrollback();
        screen.set_scrollback(1);
        session.history = screen.scrollback() > 0;
        screen.set_scrollback(shown);
        session.state = match session.state {
            State::Connecting { typing: true } => State::Typing,
            State::Connecting { typing: false } => State::Connected { up: 0 },
            state => state,
        };
        if let State::Connected { up } | State::Closed { up, .. } = &mut session.state {
            *up = shown;
        }
    }

    pub(crate) fn ended(&mut self, id: u64, code: i32) {
        let why = if code == 0 {
            Closed::ShellEnded
        } else {
            Closed::Exit(code)
        };
        self.end(id, why);
    }

    pub(crate) fn resize(&mut self, size: (u16, u16)) -> Vec<Command> {
        if size == self.size {
            return Vec::new();
        }
        self.size = size;
        for session in &mut self.list {
            session.screen.screen_mut().set_size(size.0, size.1);
        }
        self.live()
            .map(|session| Command::TermResize {
                id: session.id,
                size,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap;

    #[test]
    fn each_reader_follows_the_one_state() {
        let leave = "Ctrl-] leave (session stays open)";
        let connect = "t type in the terminal";
        let again = "t connect again";
        let scroll = "j/k scroll";
        let close = "c close session";
        let states = [
            State::Connecting { typing: true },
            State::Connecting { typing: false },
            State::Typing,
            State::Connected { up: 0 },
            State::Connected { up: 3 },
            ended(Closed::ShellEnded),
            ended(Closed::Exit(1)),
            ended(Closed::ByYou),
            ended(Closed::Limit),
            State::Closed {
                why: Closed::Limit,
                up: 2,
            },
        ];

        let words: Vec<String> = states.iter().map(State::word).collect();
        let keys = |can_type: bool, can_scroll: bool| -> Vec<Vec<String>> {
            states
                .iter()
                .map(|state| {
                    keymap::session_rows(Some(*state), can_type, can_scroll)
                        .iter()
                        .filter_map(keymap::Row::line_text)
                        .collect()
                })
                .collect()
        };
        let marked: Vec<bool> = states.iter().map(State::marked).collect();
        let typed: Vec<bool> = states.iter().map(State::typed).collect();

        assert_eq!(
            words,
            [
                "connecting…",
                "connecting…",
                "typing",
                "connected",
                "3 lines up",
                "closed: the shell ended",
                "closed: exit 1",
                "closed: by you",
                "closed: the limit of four",
                "2 lines up",
            ]
        );
        let typing: &[&str] = &[leave];
        let cases: [(bool, bool, &[&str], &[&str]); 4] = [
            (true, true, &[connect, scroll, close], &[again, scroll]),
            (true, false, &[connect, close], &[again]),
            (false, true, &[scroll, close], &[scroll]),
            (false, false, &[close], &[]),
        ];
        for (can_type, can_scroll, open, closed) in cases {
            assert_eq!(
                keys(can_type, can_scroll),
                [typing, open, typing, open, open, closed, closed, closed, closed, closed],
                "{can_type} {can_scroll}"
            );
        }
        assert_eq!(
            marked,
            [true, true, true, true, true, false, false, false, false, false]
        );
        assert_eq!(
            typed,
            [true, false, true, false, false, false, false, false, false, false]
        );
    }

    #[test]
    fn scrolling_needs_an_open_or_closed_session_with_lines_above_the_screen() {
        let mut sessions = Sessions::new();
        let lines: String = (0..40).map(|line| format!("line {line}\r\n")).collect();
        let can_scroll =
            |sessions: &Sessions, device: &str| sessions.of(device).unwrap().can_scroll();

        let (long, _) = sessions.open("nobs-t-a");
        sessions.leave();
        let connecting = can_scroll(&sessions, "nobs-t-a");
        sessions.output(long, b"short\r\n");
        let no_scrollback = can_scroll(&sessions, "nobs-t-a");
        sessions.output(long, lines.as_bytes());
        let scrollback = can_scroll(&sessions, "nobs-t-a");
        sessions.scroll("nobs-t-a", true, 3);
        let scrolled_up = can_scroll(&sessions, "nobs-t-a");
        sessions.resize((30, 90));
        let resized = can_scroll(&sessions, "nobs-t-a");
        sessions.close(long, Closed::ByYou);
        let closed_up = can_scroll(&sessions, "nobs-t-a");
        sessions.scroll("nobs-t-a", false, 3);
        let closed_with_scrollback = can_scroll(&sessions, "nobs-t-a");

        let (typing, _) = sessions.open("nobs-t-b");
        sessions.output(typing, lines.as_bytes());
        let typed = can_scroll(&sessions, "nobs-t-b");

        let (short, _) = sessions.open("nobs-t-c");
        sessions.leave();
        sessions.output(short, b"short\r\n");
        sessions.close(short, Closed::ByYou);
        let closed_without_scrollback = can_scroll(&sessions, "nobs-t-c");

        assert_eq!(
            [
                connecting,
                no_scrollback,
                scrollback,
                scrolled_up,
                resized,
                closed_up,
                closed_with_scrollback,
                typed,
                closed_without_scrollback,
            ],
            [false, false, true, true, true, true, true, false, false]
        );
    }

    #[test]
    fn output_leaves_the_view_where_a_plain_screen_puts_it() {
        let lines: String = (0..40).map(|line| format!("line {line}\r\n")).collect();
        let mut sessions = Sessions::new();
        let (id, _) = sessions.open("nobs-t-a");
        sessions.leave();
        let (rows, cols) = sessions.size();
        let mut plain = vt100::Parser::new(rows, cols, LOG_LINES);
        let views = |sessions: &Sessions, plain: &vt100::Parser| {
            let session = sessions.of("nobs-t-a").unwrap();
            (
                session.screen.screen().scrollback(),
                plain.screen().scrollback(),
            )
        };

        sessions.output(id, lines.as_bytes());
        plain.process(lines.as_bytes());
        let at_bottom = views(&sessions, &plain);
        sessions.scroll("nobs-t-a", true, 3);
        plain.screen_mut().set_scrollback(3);
        sessions.output(id, b"more\r\n");
        plain.process(b"more\r\n");
        let scrolled_up = views(&sessions, &plain);

        assert_eq!([at_bottom, scrolled_up], [(0, 0), (4, 4)]);
    }

    #[test]
    fn the_word_names_the_place_of_the_view_after_output_and_scrolling() {
        let lines: String = (0..40).map(|line| format!("line {line}\r\n")).collect();
        let mut sessions = Sessions::new();
        let (id, _) = sessions.open("nobs-t-a");
        sessions.leave();
        let word = |sessions: &Sessions| sessions.of("nobs-t-a").unwrap().state.word();

        sessions.output(id, lines.as_bytes());
        sessions.scroll("nobs-t-a", true, 3);
        sessions.output(id, b"more\r\n");
        let after_output = word(&sessions);
        sessions.scroll("nobs-t-a", false, 4);
        let at_bottom = word(&sessions);

        assert_eq!([after_output, at_bottom], ["4 lines up", "connected"]);
    }

    fn ended(why: Closed) -> State {
        State::Closed { why, up: 0 }
    }

    fn opened(sessions: &mut Sessions, device: &str) -> Option<String> {
        let (_, limited) = sessions.open(device);
        let closed = limited.map(|(command, name)| {
            let id = id_of(sessions, &name);
            assert_eq!(command, Command::TermClose(id));
            name
        });
        assert!(sessions.live().count() <= LIMIT, "{device}");
        assert_eq!(
            state_of(sessions, device),
            Some(State::Connecting { typing: true })
        );
        closed
    }

    fn id_of(sessions: &Sessions, device: &str) -> u64 {
        sessions.of(device).unwrap().id
    }

    fn state_of(sessions: &Sessions, device: &str) -> Option<State> {
        sessions.of(device).map(|session| session.state)
    }

    #[test]
    fn the_fifth_closes_the_oldest_closed_then_the_open_one_left_longest_ago_never_the_typed_one() {
        let mut sessions = Sessions::new();
        for device in ["nobs-t-a", "nobs-t-b", "nobs-t-c", "nobs-t-d"] {
            assert_eq!(opened(&mut sessions, device), None);
            sessions.leave();
        }
        sessions.ended(id_of(&sessions, "nobs-t-b"), 0);

        assert_eq!(opened(&mut sessions, "nobs-t-e"), None);
        assert_eq!(state_of(&sessions, "nobs-t-b"), None);
        sessions.leave();
        assert!(sessions.resume("nobs-t-a"));
        sessions.leave();

        let closed = opened(&mut sessions, "nobs-t-f");
        assert_eq!(closed.as_deref(), Some("nobs-t-c"));
        assert_eq!(state_of(&sessions, "nobs-t-c"), Some(ended(Closed::Limit)));
        sessions.leave();
        assert!(sessions.resume("nobs-t-d"));

        let closed = opened(&mut sessions, "nobs-t-g");
        assert_eq!(closed.as_deref(), Some("nobs-t-e"));
        assert_eq!(state_of(&sessions, "nobs-t-c"), None);
        assert_eq!(
            state_of(&sessions, "nobs-t-d"),
            Some(State::Connecting { typing: true })
        );
        let live: Vec<&str> = sessions
            .live()
            .map(|session| session.device.as_str())
            .collect();
        assert_eq!(live, ["nobs-t-a", "nobs-t-d", "nobs-t-f", "nobs-t-g"]);
    }

    #[test]
    fn a_place_is_made_by_dropping_the_session_closed_longest_ago_not_the_one_opened_first() {
        let mut sessions = Sessions::new();
        for device in ["nobs-t-a", "nobs-t-b", "nobs-t-c", "nobs-t-d"] {
            opened(&mut sessions, device);
            sessions.leave();
        }
        sessions.ended(id_of(&sessions, "nobs-t-b"), 0);
        sessions.ended(id_of(&sessions, "nobs-t-a"), 0);

        assert_eq!(opened(&mut sessions, "nobs-t-e"), None);

        assert_eq!(state_of(&sessions, "nobs-t-b"), None);
        assert_eq!(
            state_of(&sessions, "nobs-t-a"),
            Some(ended(Closed::ShellEnded))
        );
    }

    #[test]
    fn never_more_than_four_connect_or_stay_open() {
        let mut sessions = Sessions::new();
        let devices = ["nobs-t-a", "nobs-t-b", "nobs-t-c", "nobs-t-d", "nobs-t-e"];
        for round in 0..30 {
            let device = devices[(round * 7) % devices.len()];
            if !sessions.resume(device) {
                opened(&mut sessions, device);
            }
            if round % 5 == 0 {
                sessions.ended(id_of(&sessions, device), 1);
            } else {
                sessions.leave();
            }
            assert!(sessions.live().count() <= LIMIT, "{round}");
        }
    }
}
