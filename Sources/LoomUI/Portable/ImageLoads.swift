import Foundation
import LoomApp; import LoomCore

struct LoomImageKey: Hashable {
    let name: String
    let width: CGFloat
    let height: CGFloat
    let scale: CGFloat
    let options: LoomImageOptions

    init(name: String, size: CGSize, scale: CGFloat, options: LoomImageOptions) {
        self.name = name
        width = size.width
        height = size.height
        self.scale = scale
        self.options = options
    }

    var size: CGSize { CGSize(width: width, height: height) }
}

final class LoomImageLoads {
    typealias Deliver = (_ image: LoomPixelImage?, _ final: Bool) -> Void
    typealias Update = (_ image: LoomPixelImage?, _ animated: Bool) -> Void
    typealias Start = (_ key: LoomImageKey, _ deliver: @escaping Deliver) -> (() -> Void)?
    typealias Render = (_ image: LoomPixelImage, _ key: LoomImageKey) -> LoomPixelImage?

    struct Loader {
        let prefix: String
        let start: Start
        let render: Render
    }

    private final class Subscriber {
        let update: Update
        var shown: Bool
        var cancelled = false

        init(update: @escaping Update, shown: Bool) {
            self.update = update
            self.shown = shown
        }
    }

    private typealias Stage = (number: Int, image: LoomPixelImage?, final: Bool)

    private final class Job {
        let key: LoomImageKey
        var subscribers: [Subscriber] = []
        var cancelLoad: (() -> Void)?
        private let lock = NSLock()
        private var waiting: Stage?
        private var ready: Stage?
        private var last = 0
        private var drawn = 0
        private var closed = false

        init(_ key: LoomImageKey) { self.key = key }

        func offer(_ image: LoomPixelImage?, final: Bool) -> Bool {
            lock.withLock {
                guard !closed else { return false }
                defer { waiting = (last, image, final) }
                (last, closed) = (last + 1, final)
                return waiting == nil
            }
        }

        func takeWaiting() -> Stage? {
            lock.withLock {
                defer { waiting = nil }
                return waiting
            }
        }

        func finished(_ stage: Stage) -> Bool {
            lock.withLock {
                guard stage.number > drawn else { return false }
                defer { ready = stage }
                drawn = stage.number
                return ready == nil
            }
        }

        func takeReady() -> Stage? {
            lock.withLock {
                defer { ready = nil }
                return ready
            }
        }

        func stop() {
            lock.withLock { (waiting, ready, closed) = (nil, nil, true) }
            let cancel = cancelLoad
            cancelLoad = nil
            cancel?()
        }
    }

    private let cache: LoomImageCache<LoomImageKey>
    private let queue: OperationQueue
    private let deliveries: LoomImageDeliveries
    private let schedule: (@escaping () -> Void) -> Void
    private var loaders: [Loader] = []
    private var jobs: [LoomImageKey: Job] = [:]
    private var pending: [(job: Job, loader: Loader)] = []

    var active: Int { jobs.count }

    init(cache: LoomImageCache<LoomImageKey>, queue: OperationQueue, deliveries: LoomImageDeliveries,
         schedule: @escaping (@escaping () -> Void) -> Void = { action in DispatchQueue.main.async { action() } }) {
        self.cache = cache
        self.queue = queue
        self.deliveries = deliveries
        self.schedule = schedule
    }

    deinit {
        for job in jobs.values { job.stop() }
    }

    func register(_ loader: Loader) { loaders.append(loader) }

    func handles(_ name: String) -> Bool { loader(for: name) != nil }

    private func loader(for name: String) -> Loader? { loaders.first { name.hasPrefix($0.prefix) } }

    func hasReadyImage(_ key: LoomImageKey) -> Bool { cache.delivery(key) != nil }

    func load(_ key: LoomImageKey, update: @escaping Update) -> LoomImageRequest? {
        let cached = cache.delivery(key)
        if let cached, cached.final {
            update(cached.image, false)
            return nil
        }
        guard let loader = loader(for: key.name) else { return nil }
        if let cached { update(cached.image, false) }
        let job = jobs[key] ?? makeJob(key, loader)
        let subscriber = Subscriber(update: update, shown: cached != nil)
        job.subscribers.append(subscriber)
        return LoomImageRequest { [weak self, weak job, weak subscriber] in
            subscriber?.cancelled = true
            guard let self, let job, self.jobs[key] === job else { return }
            job.subscribers.removeAll { $0.cancelled }
            if job.subscribers.isEmpty {
                self.jobs[key] = nil
                job.stop()
            }
        }
    }

    private func makeJob(_ key: LoomImageKey, _ loader: Loader) -> Job {
        let job = Job(key)
        jobs[key] = job
        pending.append((job, loader))
        if pending.count == 1 { schedule { [weak self] in self?.startPending() } }
        return job
    }

    private func startPending() {
        let batch = pending
        pending.removeAll()
        for (job, loader) in batch where jobs[job.key] === job {
            let cancel = loader.start(job.key) { [weak self, weak job, queue, deliveries] image, final in
                guard final || image != nil, job?.offer(image, final: final) == true else { return }
                let operation = BlockOperation { [weak self, weak job] in
                    guard let job, let stage = job.takeWaiting() else { return }
                    let image = stage.image.flatMap { loader.render($0, job.key) }
                    guard stage.final || image != nil, job.finished((stage.number, image, stage.final)) else { return }
                    deliveries.add { [weak self, weak job] in
                        if let job { self?.finish(job) }
                    }
                }
                operation.queuePriority = .veryHigh
                queue.addOperation(operation)
            }
            if jobs[job.key] === job { job.cancelLoad = cancel } else { cancel?() }
        }
    }

    private func finish(_ job: Job) {
        guard jobs[job.key] === job, let stage = job.takeReady() else { return }
        if stage.final, let image = stage.image { cache.set(job.key, image) }
        else { cache.stage(job.key, stage.image) }
        if stage.final {
            jobs[job.key] = nil
            job.cancelLoad = nil
        }
        for subscriber in job.subscribers where !subscriber.cancelled {
            subscriber.update(stage.image, subscriber.shown)
            if stage.image != nil { subscriber.shown = true }
        }
        if stage.final { job.subscribers.removeAll() }
    }
}

final class LoomImageDeliveries {
    private let limit: Int
    private let schedule: (@escaping () -> Void) -> Void
    private let commit: (@escaping () -> Void) -> Void
    private let lock = NSLock()
    private var waiting: [() -> Void] = []

    init(limit: Int, schedule: @escaping (@escaping () -> Void) -> Void = { action in DispatchQueue.main.async { action() } },
         commit: @escaping (@escaping () -> Void) -> Void) {
        self.limit = limit
        self.schedule = schedule
        self.commit = commit
    }

    func add(_ action: @escaping () -> Void) {
        let first = lock.withLock {
            waiting.append(action)
            return waiting.count == 1
        }
        if first { schedule { self.drain() } }
    }

    private func drain() {
        let (batch, more) = lock.withLock {
            let batch = waiting.prefix(limit)
            waiting.removeFirst(batch.count)
            return (batch, !waiting.isEmpty)
        }
        if more { schedule { self.drain() } }
        commit {
            for action in batch { action() }
        }
    }
}
