import AppKit

struct CallWindowTransitionOracle {
    struct Spring {
        let omega: Double
        let damping: Double

        static let position = Spring(omega: 21.0, damping: 0.84)
        static let width = Spring(omega: 22.5, damping: 0.74)
        static let height = Spring(omega: 19.0, damping: 0.76)
        static let openness = Spring(omega: 21.0, damping: 1.0)
        static let collapse = Spring(omega: 23.56, damping: 1.0)
        static let reveal = Spring(omega: 18.0, damping: 0.62)
        static let bounce = Spring(omega: 20.0, damping: 0.45)

        func remaining(at time: Double) -> CGFloat {
            if self.damping < 1 {
                let dampedOmega = self.omega * sqrt(1 - self.damping * self.damping)
                return CGFloat(exp(-self.damping * self.omega * time) * (cos(dampedOmega * time) + self.damping * self.omega / dampedOmega * sin(dampedOmega * time)))
            }
            return CGFloat((1 + self.omega * time) * exp(-self.omega * time))
        }
    }
}
