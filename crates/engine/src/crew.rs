use std::cell::UnsafeCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::Ordering::{AcqRel, Relaxed, SeqCst};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64};
use std::sync::{Arc, OnceLock};
use std::thread::{JoinHandle, Thread};
use std::time::{Duration, Instant};

use zeststepper_dsp::common::flush_denormals;

const TASKS: usize = 2048;
const SPINS: u32 = 300;
const NAP: Duration = Duration::from_micros(20);
const PATIENCE: Duration = Duration::from_secs(1);
pub const MOST_HELPERS: usize = 7;

#[derive(Debug, Default)]
pub struct Plan {
    waits: Vec<u32>,
    followers: Vec<Vec<u32>>,
    first: Vec<u32>,
}

impl Plan {
    pub fn new(needs: &[Vec<usize>], is_late: impl Fn(usize) -> bool) -> Self {
        let mut followers = vec![Vec::new(); needs.len()];
        for (task, needs) in needs.iter().enumerate() {
            needs.iter().for_each(|need| followers[*need].push(task as u32));
        }
        let free = |late: bool| (0..needs.len()).filter(|i| needs[*i].is_empty()).filter(|i| is_late(*i) == late).map(|i| i as u32).collect::<Vec<_>>();
        let first = [free(false), free(true)].concat();
        Self { waits: needs.iter().map(|n| n.len() as u32).collect(), followers, first }
    }

    pub fn len(&self) -> usize {
        self.waits.len()
    }

    pub fn is_empty(&self) -> bool {
        self.waits.is_empty()
    }
}

type Task<'a> = dyn Fn(usize, usize) + Sync + 'a;

#[derive(Clone, Copy)]
struct Job {
    task: *const Task<'static>,
    plan: *const Plan,
}

pub struct Crew {
    round: AtomicU32,
    head: AtomicU64,
    tail: AtomicU32,
    slots: Box<[AtomicU64]>,
    waits: Box<[AtomicU32]>,
    count: AtomicU32,
    done: AtomicU32,
    job: UnsafeCell<Option<Job>>,
    helpers: AtomicU32,
    idle: AtomicU32,
    threads: [OnceLock<Thread>; MOST_HELPERS],
    is_closed: AtomicBool,
    has_failed: AtomicBool,
    work: AtomicU64,
}

unsafe impl Send for Crew {}
unsafe impl Sync for Crew {}

impl Default for Crew {
    fn default() -> Self {
        Self {
            round: AtomicU32::new(0),
            head: AtomicU64::new(0),
            tail: AtomicU32::new(0),
            slots: (0..=TASKS).map(|_| AtomicU64::new(0)).collect(),
            waits: (0..TASKS).map(|_| AtomicU32::new(0)).collect(),
            count: AtomicU32::new(0),
            done: AtomicU32::new(0),
            job: UnsafeCell::new(None),
            helpers: AtomicU32::new(0),
            idle: AtomicU32::new(0),
            threads: [const { OnceLock::new() }; MOST_HELPERS],
            is_closed: AtomicBool::new(false),
            has_failed: AtomicBool::new(false),
            work: AtomicU64::new(0),
        }
    }
}

pub struct Threads {
    crew: Arc<Crew>,
    list: Vec<JoinHandle<()>>,
}

impl Drop for Threads {
    fn drop(&mut self) {
        self.crew.close();
        for thread in self.list.drain(..) {
            let _ = thread.join();
        }
    }
}

pub fn helper_count() -> usize {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    (cores / 2).saturating_sub(1).min(MOST_HELPERS)
}

fn is_real_time() -> bool {
    let policy = unsafe { libc::sched_getscheduler(0) } & !libc::SCHED_RESET_ON_FORK;
    policy == libc::SCHED_FIFO || policy == libc::SCHED_RR
}

impl Crew {
    pub fn helpers(&self) -> usize {
        self.helpers.load(Relaxed) as usize
    }

    pub fn start(self: &Arc<Self>, count: usize) -> Threads {
        let list = (0..count.min(MOST_HELPERS)).map(|_| {
            let crew = self.clone();
            std::thread::spawn(move || crew.help(false))
        });
        Threads { crew: self.clone(), list: list.collect() }
    }

    pub fn take_work(&self) -> f32 {
        self.work.swap(0, Relaxed) as f32 * 1e-9
    }

    pub fn close(&self) {
        self.is_closed.store(true, SeqCst);
        self.threads.iter().filter_map(OnceLock::get).for_each(Thread::unpark);
    }

    pub fn run(&self, plan: &Plan, with_help: bool, task: &Task<'_>) {
        let count = plan.len();
        if !with_help || !(3..=TASKS).contains(&count) || self.helpers() == 0 {
            let started = Instant::now();
            (0..count).for_each(|i| task(i, 0));
            self.work.fetch_add(started.elapsed().as_nanos() as u64, Relaxed);
            return;
        }
        let round = self.round.load(Relaxed).wrapping_add(1).max(1);
        self.round.store(round, Relaxed);
        for (to, waits) in self.waits.iter().zip(&plan.waits) {
            to.store(*waits, Relaxed);
        }
        let task: *const Task<'_> = task;
        let task = unsafe { std::mem::transmute::<*const Task<'_>, *const Task<'static>>(task) };
        unsafe { *self.job.get() = Some(Job { task, plan }) };
        self.tail.store(0, Relaxed);
        self.done.store(0, SeqCst);
        self.count.store(count as u32, SeqCst);
        self.head.store((round as u64) << 32, SeqCst);
        plan.first.iter().for_each(|task| self.push(*task));
        self.wake(plan.first.len() as i32 - 1);
        let mut spins = 0;
        while self.done.load(SeqCst) < count as u32 {
            if let Some(task) = self.take() {
                self.perform(task, 0);
                spins = 0;
            } else if spins < SPINS {
                spins += 1;
                std::hint::spin_loop();
            } else {
                std::thread::sleep(NAP);
            }
        }
        assert!(!self.has_failed.swap(false, Relaxed), "a device failed");
    }

    pub fn help(&self, needs_real_time: bool) {
        let started = Instant::now();
        while needs_real_time && !is_real_time() {
            if started.elapsed() > PATIENCE || self.is_closed.load(SeqCst) {
                log::warn!("A helper thread was not given real-time priority and is not used");
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        flush_denormals();
        let number = self.helpers.fetch_add(1, SeqCst) as usize;
        let Some(place) = self.threads.get(number) else {
            self.helpers.fetch_sub(1, SeqCst);
            return;
        };
        let _ = place.set(std::thread::current());
        let bit = 1 << number;
        let mut spins = 0;
        while !self.is_closed.load(SeqCst) {
            if let Some(task) = self.take() {
                self.perform(task, number + 1);
                spins = 0;
                continue;
            }
            if spins < SPINS && self.done.load(Relaxed) < self.count.load(Relaxed) {
                spins += 1;
                std::hint::spin_loop();
                continue;
            }
            spins = 0;
            self.idle.fetch_or(bit, SeqCst);
            if !self.is_ready() && !self.is_closed.load(SeqCst) {
                std::thread::park();
            }
            self.idle.fetch_and(!bit, SeqCst);
        }
    }

    fn next(&self) -> Option<(u64, u64)> {
        let head = self.head.load(SeqCst);
        let slot = self.slots[(head as u32 as usize).min(TASKS)].load(SeqCst);
        (head >> 32 != 0 && slot >> 32 == head >> 32).then_some((head, slot))
    }

    fn is_ready(&self) -> bool {
        self.next().is_some()
    }

    fn take(&self) -> Option<usize> {
        while let Some((head, slot)) = self.next() {
            if self.head.compare_exchange(head, head + 1, SeqCst, SeqCst).is_ok() {
                return Some(slot as u32 as usize);
            }
        }
        None
    }

    fn push(&self, task: u32) {
        let place = self.tail.fetch_add(1, SeqCst) as usize;
        let round = self.round.load(Relaxed) as u64;
        self.slots[place].store(round << 32 | task as u64, SeqCst);
    }

    fn wake(&self, mut count: i32) {
        while count > 0 {
            let idle = self.idle.load(SeqCst);
            if idle == 0 {
                return;
            }
            let bit = idle.isolate_lowest_one();
            if self.idle.fetch_and(!bit, SeqCst) & bit != 0 {
                if let Some(thread) = self.threads[bit.trailing_zeros() as usize].get() {
                    thread.unpark();
                }
                count -= 1;
            }
        }
    }

    fn finish(&self, plan: &Plan, task: usize, started: Instant) {
        self.work.fetch_add(started.elapsed().as_nanos() as u64, Relaxed);
        let mut ready = 0;
        for next in &plan.followers[task] {
            if self.waits[*next as usize].fetch_sub(1, AcqRel) == 1 {
                self.push(*next);
                ready += 1;
            }
        }
        self.wake(ready - 1);
        self.done.fetch_add(1, SeqCst);
    }

    fn perform(&self, task: usize, who: usize) {
        let Some(job) = (unsafe { *self.job.get() }) else { return };
        let plan = unsafe { &*job.plan };
        let started = Instant::now();
        if catch_unwind(AssertUnwindSafe(|| unsafe { (*job.task)(task, who) })).is_err() {
            self.has_failed.store(true, Relaxed);
        }
        self.finish(plan, task, started);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_task_runs_once_after_what_it_needs() {
        let crew = Arc::new(Crew::default());
        let _threads = crew.start(4);
        while crew.helpers() < 4 {
            std::thread::yield_now();
        }
        let mut dice = 7u32;
        let mut roll = |most: usize| {
            dice = dice.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (dice >> 8) as usize % most.max(1)
        };
        for round in 0..3000 {
            let count = 3 + roll(40);
            let needs: Vec<Vec<usize>> = (0..count)
                .map(|i| {
                    let mut needs: Vec<usize> = (0..roll(4).min(i)).map(|_| roll(i)).collect();
                    needs.sort_unstable();
                    needs.dedup();
                    needs
                })
                .collect();
            let plan = Plan::new(&needs, |i| i % 2 == 0);
            let runs: Vec<AtomicU32> = (0..count).map(|_| AtomicU32::new(0)).collect();
            let work = roll(300);
            crew.run(&plan, true, &|task, who| {
                assert!(who <= 4);
                assert!(needs[task].iter().all(|n| runs[*n].load(SeqCst) == 1), "round {round}, task {task}");
                (0..work).for_each(|_| std::hint::spin_loop());
                runs[task].fetch_add(1, SeqCst);
            });
            assert!(runs.iter().all(|r| r.load(SeqCst) == 1), "round {round}");
        }
    }
}
