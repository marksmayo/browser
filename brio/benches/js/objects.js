// Classes, method calls and property reads: a small task scheduler, as in an OS kernel.
class Task {
  constructor(id, priority, work) {
    this.id = id;
    this.priority = priority;
    this.work = work;
    this.done = 0;
    this.next = null;
  }
  run(scheduler) {
    this.done++;
    this.work--;
    return this.work > 0 ? this : null;
  }
}

class IoTask extends Task {
  run(scheduler) {
    scheduler.io += this.priority;
    return super.run(scheduler);
  }
}

class Scheduler {
  constructor() {
    this.head = null;
    this.io = 0;
    this.steps = 0;
  }
  add(task) {
    if (this.head === null || task.priority > this.head.priority) {
      task.next = this.head;
      this.head = task;
      return;
    }
    let at = this.head;
    while (at.next !== null && at.next.priority >= task.priority) at = at.next;
    task.next = at.next;
    at.next = task;
  }
  run() {
    while (this.head !== null) {
      const task = this.head;
      this.head = task.next;
      task.next = null;
      this.steps++;
      const again = task.run(this);
      if (again !== null) this.add(again);
    }
  }
}

const s = new Scheduler();
for (let i = 0; i < 200; i++) {
  s.add(i % 3 === 0 ? new IoTask(i, i % 17, 20 + (i % 7)) : new Task(i, i % 13, 15 + (i % 5)));
}
s.run();
if (s.steps !== 3802 || s.io !== 12165) throw new Error("objects: wrong result " + s.steps + " " + s.io);
