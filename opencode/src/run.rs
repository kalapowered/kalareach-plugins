// SPDX-License-Identifier: Apache-2.0

//! OpenCode in the terminal. It gets a private server and the OpenCode screen on it, until the
//! person leaves that screen. Whenever that can't work, plain OpenCode runs instead.

use crate::api::Api;
use crate::args::{self, Plan};
use crate::link::{Down, Up};
use crate::prepare::{self, Prepare};
use crate::requests::{self, Requests};
use crate::server::{self, Said, Says, Server};
use crate::version;
use kr_plugin::api::stand_in::{Act, Happened, Side, StandIn};
use kr_plugin::stand_in::{act, tell};
use kr_plugin::sync::mpsc;
use kr_plugin::time::{Duration, Instant, sleep, sleep_until};
use kr_plugin::{Event, Events, Started, random, spawn, warning};
use std::pin::Pin;
use std::rc::Rc;

/// A start that takes longer than this is said to take its time.
const SLOW: Duration = Duration::from_secs(2);
/// A prompt that went on just before a stop is with the server by then, for the stop to stop it too.
const ARRIVES: Duration = Duration::from_millis(200);
/// How long the main process has to come and hear that plain OpenCode runs.
const HEARS: Duration = Duration::from_secs(2);

pub async fn run(started: Started, place: StandIn) {
    let events = started.events;
    let plan = args::plan(&place.args, &place.folders);
    let (Some(plan), Some(proxy)) = (plan, place.proxy.clone()) else { return plain().await };
    let _ = act(Act::Go, &[]).await;
    let password = random::hex(24);
    let instance = random::hex(4);
    let folder = plan.folder.clone().unwrap_or_else(|| place.folder.clone());
    // With the password, so never to the server's own port, which may be anybody's later.
    let Some(through) = Api::new(&proxy, &password, &folder) else { return plain().await };
    let record = prepare::record(place.group, &instance);
    let mut run = Run {
        prepare: Rc::new(Prepare::new(through.clone(), record)),
        place,
        plan,
        proxy,
        password,
        instance,
        folder,
        events,
        joined: false,
        stage: Stage::Quick,
        says: None,
        server: 0,
        drawn: 0,
        requests: Requests::default(),
        seen: false,
        shows: None,
        restarted: Vec::new(),
    };
    if run.until_awake().await {
        let prepare = run.prepare.clone();
        spawn(async move { prepare.clean_up().await });
        run.screen().await;
    }
}

/// `kr` starts the plain one only while nothing can have been said here: the first words would be said
/// again. After that there is nothing left but to leave.
async fn plain() {
    if act(Act::Plain, &[]).await.is_err() {
        leave(1, Some("OpenCode's screen didn't start. Type opencode to go on.")).await;
    }
}

async fn leave(code: i32, text: Option<&str>) {
    let _ = act(Act::Leave { code, text: text.map(str::to_owned) }, &[]).await;
}

/// Where the start stands.
#[derive(PartialEq)]
enum Stage {
    Quick,
    /// It takes its time.
    Slow,
    Up,
}

struct Run {
    place: StandIn,
    plan: Plan,
    /// Where the screen and the main process reach the server.
    proxy: String,
    /// What they say there.
    password: String,
    /// New for each start.
    instance: String,
    /// Where OpenCode works.
    folder: String,
    events: Events,
    /// The main process follows us.
    joined: bool,
    stage: Stage,
    /// To a server that is on its way: what it says.
    says: Option<mpsc::UnboundedSender<Said>>,
    /// The number of the server that runs, and that of the screen: the last one can still say
    /// something once the next is there.
    server: u64,
    drawn: u64,
    prepare: Rc<Prepare>,
    requests: Requests,
    /// The screen has asked for something.
    seen: bool,
    /// The conversation on the screen.
    shows: Option<String>,
    /// When the server was started again.
    restarted: Vec<Instant>,
}

/// What a step of the main loop comes to.
enum Next {
    Go,
    /// Another conversation is to be on the screen.
    Show(String),
    Restart,
    /// The end, with this code. `told`: somebody asked us to go, and nobody left.
    End {
        code: i32,
        told: bool,
    },
}

/// A server that is on its way.
type Coming = Pin<Box<dyn Future<Output = Result<Server, &'static str>>>>;

async fn arrived(coming: &mut Option<Coming>) -> Result<Server, &'static str> {
    match coming {
        Some(coming) => coming.await,
        None => std::future::pending().await,
    }
}

impl Run {
    fn tell(&self, up: &Up) {
        if self.joined {
            tell(Act::Tell, &serde_json::to_vec(up).unwrap_or_default());
        }
    }

    /// The main process is here, so it hears everything.
    fn joined(&mut self) {
        self.joined = true;
        self.tell(&Up::Hello {
            instance: self.instance.clone(),
            url: self.proxy.clone(),
            password: self.password.clone(),
            folder: self.folder.clone(),
            quits: true,
            picks: self.plan.first != self.plan.again && self.shows.is_none(),
        });
        if self.stage == Stage::Slow {
            self.tell(&Up::Starting);
        }
        if let Some(session) = self.shows.clone() {
            self.tell(&Up::Screen { session });
        }
    }

    /// Gets a server.
    fn start(&mut self) -> Coming {
        let (says, heard) = mpsc::unbounded_channel();
        self.says = Some(says);
        let folder = self.folder.clone();
        Box::pin(async move { server::awake(&folder, heard).await })
    }

    /// Runs until the server is up. False if this is over by then: the person can leave while it
    /// starts, here or from a phone.
    async fn until_awake(&mut self) -> bool {
        let mut coming = Some(self.start());
        let slow = Instant::now() + SLOW;
        let server = loop {
            kr_plugin::select! {
                // Leaving counts, also when the server came up just then.
                biased;
                event = self.events.next() => match self.happened(event) {
                    Next::End { code, .. } => {
                        leave(code, None).await;
                        return false;
                    }
                    Next::Go | Next::Show(_) | Next::Restart => {}
                },
                server = arrived(&mut coming) => break server,
                () = sleep_until(slow), if self.stage == Stage::Quick => {
                    let text = "OpenCode is starting. Press Ctrl+C to stop.".to_owned();
                    let _ = act(Act::Say { text }, &[]).await;
                    self.stage = Stage::Slow;
                    self.tell(&Up::Starting);
                }
            }
        };
        drop(coming);
        let why = match server {
            Ok(server) if self.arrived(&server).await => return true,
            Ok(_) => "its server stopped as it had started",
            Err(why) => why,
        };
        self.give_up(why).await;
        false
    }

    /// Nothing goes to a server before it has proved to be one that answers. False if it has gone
    /// meanwhile.
    async fn arrived(&mut self, server: &Server) -> bool {
        self.says = None;
        self.server = server.number;
        let to = requests::pass_to(&server.url, &self.password, &server.password);
        if act(to, &[]).await.is_err() {
            return false;
        }
        if std::mem::replace(&mut self.stage, Stage::Up) == Stage::Slow {
            self.tell(&Up::Ready);
        }
        true
    }

    /// Plain OpenCode has to run after all. A phone hears that before our end of the line is gone.
    async fn give_up(&mut self, why: &str) {
        warning!("plain OpenCode runs: {why}");
        let (real, folder) = (self.place.real.clone(), self.place.folder.clone());
        // Which version it is takes a moment, and so does the main process. Nobody who leaves
        // meanwhile, here or from a phone, gets a plain one.
        let version = async move { version::other(&real, &folder).await };
        let until = sleep(HEARS);
        kr_plugin::pin!(version, until);
        let (mut other, mut waited) = (None, false);
        while other.is_none() || !(self.joined || waited) {
            kr_plugin::select! {
                biased;
                event = self.events.next() => {
                    if let Next::End { code, .. } = self.happened(event) {
                        return leave(code, None).await;
                    }
                }
                found = &mut version, if other.is_none() => other = Some(found),
                () = &mut until, if !waited => waited = true,
            }
        }
        self.tell(&Up::Plain { other: other.flatten() });
        plain().await;
    }

    /// Runs the OpenCode screen until the person leaves it.
    async fn screen(&mut self) {
        let mut coming: Option<Coming> = None;
        let mut words = self.plan.first.clone();
        loop {
            words.extend(["--server".to_owned(), self.proxy.clone()]);
            let (set, unset) = server::with(&self.password);
            let args = std::mem::take(&mut words);
            match act(Act::Draw { args, set, unset }, &[]).await {
                Ok(number) => self.drawn = number,
                Err(_) => return self.end(1, false).await,
            }
            let session = loop {
                let next = kr_plugin::select! {
                    event = self.events.next() => self.happened(event),
                    server = arrived(&mut coming) => {
                        coming = None;
                        let Ok(server) = server else {
                            let _ = act(Act::EndScreen, &[]).await;
                            let text = "OpenCode's server stopped and didn't start again. Type \
                                opencode to go on.";
                            return leave(1, Some(text)).await;
                        };
                        // The screen waits for a server at the same place and goes on.
                        match self.arrived(&server).await {
                            true => Next::Go,
                            false => Next::Restart,
                        }
                    }
                };
                match next {
                    Next::Go => {}
                    Next::Show(session) => break session,
                    Next::Restart => coming = Some(self.again()),
                    Next::End { code, told } => return self.end(code, told).await,
                }
            };
            words = self.words_for(&session);
            // So that going back from it to the one before counts as a change.
            self.on_screen(&session, true);
        }
    }

    /// The words that open this conversation, also in a plain OpenCode should we fail.
    fn words_for(&self, session: &str) -> Vec<String> {
        [self.plan.again.clone(), vec!["--session".to_owned(), session.to_owned()]].concat()
    }

    /// Starts the server again after it ended by itself, a few times a minute at most. The person
    /// is heard while it comes.
    fn again(&mut self) -> Coming {
        self.prepare.restarted();
        self.restarted.retain(|at| at.elapsed() < Duration::from_secs(60));
        let often = self.restarted.len() >= 3;
        self.restarted.push(Instant::now());
        match often {
            true => Box::pin(async { Err("its server keeps stopping") }),
            false => self.start(),
        }
    }

    fn happened(&mut self, event: Option<Event>) -> Next {
        let (happened, tail) = match event {
            Some(Event::StandIn(happened, tail)) => (happened, tail),
            // The `kr` around us goes, and nothing comes after that.
            Some(Event::Ended) | None => return Next::End { code: 0, told: true },
            Some(_) => return Next::Go,
        };
        match happened {
            Happened::Joined { .. } => self.joined(),
            Happened::Left => self.joined = false,
            Happened::Told => match serde_json::from_slice(&tail) {
                Ok(Down::Show { session }) => return Next::Show(session),
                Ok(Down::Quit) => return Next::End { code: 0, told: false },
                Ok(Down::Unknown) | Err(_) => {}
            },
            Happened::Signal { code, .. } => return Next::End { code, told: true },
            Happened::Head { head, method, path, headers } => {
                self.head(head, &method, &path, headers.is_empty());
            }
            Happened::Message { from: Side::Server, of, .. } => self.says(of, Says::Line(tail)),
            Happened::Ended { side: Side::Screen, of, code } if of == self.drawn => {
                return Next::End { code, told: false };
            }
            Happened::Ended { side: Side::Server, of, .. } if of == self.server => {
                return Next::Restart;
            }
            // One that is on its way, and whoever waits for it may start another.
            Happened::Ended { side: Side::Server, of, .. } => self.says(of, Says::Ended),
            _ => {}
        }
        Next::Go
    }

    fn says(&self, of: u64, what: Says) {
        if let Some(says) = &self.says {
            let _ = says.send((of, what));
        }
    }

    /// A request on its way to the server. `screens`: it is the screen's, and not the main
    /// process's, which says nothing about the screen.
    fn head(&mut self, head: u64, method: &str, path: &str, screens: bool) {
        let path = path.split('?').next().unwrap_or_default();
        if screens {
            if !std::mem::replace(&mut self.seen, true) {
                // From here on the person's words may have been said.
                let args = Some(self.plan.again.clone());
                tell(Act::Later { text: None, args }, &[]);
            }
            if let Some((session, said)) = self.requests.on_screen(method, path) {
                self.on_screen(session, said);
            }
        }
        let yes = Act::Let { head, pass: true };
        let (starts, stops) = (requests::starts(method, path), requests::stops(method, path));
        let Some(session) = starts.or(stops) else { return tell(yes, &[]) };
        let (prepare, session, starts) =
            (self.prepare.clone(), session.to_owned(), starts.is_some());
        spawn(async move {
            // A stop doesn't overtake what was said before it: that would begin after the stop.
            match starts {
                true => prepare.session(&session).await,
                false => prepare.settled(&session, ARRIVES).await,
            }
            // Words for one that ends would stay unanswered, and whoever sent them would think that
            // they are on their way.
            tell(Act::Let { head, pass: !(starts && prepare.over()) }, &[]);
        });
    }

    /// This conversation is in front of the person. `said`: they did something in it, which is told
    /// even if it was the last one, because the phone may show another since.
    fn on_screen(&mut self, session: &str, said: bool) {
        let new = self.shows.as_deref() != Some(session);
        if new {
            self.shows = Some(session.to_owned());
            let text = format!("To go on with it, run: opencode --session {session}");
            let args = Some(self.words_for(session));
            tell(Act::Later { text: Some(text), args }, &[]);
        }
        if new || said {
            self.tell(&Up::Screen { session: session.to_owned() });
        }
    }

    /// The screen has ended, or has to.
    async fn end(&mut self, code: i32, told: bool) {
        // A screen that gave up before it reached us: words that only the plain one takes. Not one
        // that the person stopped with Ctrl+C.
        let gave_up = !matches!(code, 0 | 130) && !told && !self.seen;
        // A computer that goes down sends other signals, and then nobody has left.
        if matches!(code, 0 | 130) && !told {
            self.tell(&Up::Left);
        }
        self.prepare.ends();
        let _ = act(Act::EndScreen, &[]).await;
        // It goes through the proxy, so its requests come here too.
        let prepare = self.prepare.clone();
        let back = async move { prepare.take_back().await };
        kr_plugin::pin!(back);
        loop {
            kr_plugin::select! {
                () = &mut back => break,
                event = self.events.next() => match event {
                    Some(Event::StandIn(Happened::Head { head, method, path, .. }, _)) => {
                        let path = path.split('?').next().unwrap_or_default();
                        let pass = requests::starts(&method, path).is_none();
                        tell(Act::Let { head, pass }, &[]);
                    }
                    None => break,
                    Some(_) => {}
                },
            }
        }
        match gave_up {
            true => plain().await,
            false => leave(code, None).await,
        }
    }
}
