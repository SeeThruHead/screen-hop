import HopHost
import Testing

func switched(_ events: [StreamEvent], from start: StreamSwitch = .idle) -> (StreamSwitch, [StreamEffect]) {
  events.reduce((start, [StreamEffect]())) { sofar, event in
    let (next, effect) = sofar.0.step(event)
    return (next, sofar.1 + [effect].compactMap { $0 })
  }
}

@Suite struct StreamSwitchRules {
  @Test func nothingStartsUntilFramesAreWanted() {
    #expect(switched([]).1.isEmpty)
    #expect(switched([.framesWanted(false)]).0 == .idle)
  }

  @Test func demandStartsTheStreamAndItsEndStopsIt() {
    let (after, effects) = switched([.framesWanted(true), .started, .framesWanted(false), .stopped])
    #expect(effects == [.start, .stop])
    #expect(after == .idle)
  }

  @Test func onlyOneStartOrStopIsEverInFlight() {
    let (whileStarting, startEffects) = switched([.framesWanted(true), .framesWanted(false), .framesWanted(true)])
    #expect(startEffects == [.start])
    #expect(whileStarting.phase == .starting)
    let (whileStopping, stopEffects) = switched(
      [.framesWanted(true), .started, .framesWanted(false), .framesWanted(true), .framesWanted(false)])
    #expect(stopEffects == [.start, .stop])
    #expect(whileStopping.phase == .stopping)
  }

  @Test func demandThatChangedMidwaySettlesWhenTheStepFinishes() {
    #expect(switched([.framesWanted(true), .framesWanted(false), .started]).1 == [.start, .stop])
    #expect(switched([.framesWanted(true), .started, .framesWanted(false), .framesWanted(true), .stopped]).1 == [.start, .stop, .start])
  }

  @Test func aFailureWaitsForTheNextDemandInsteadOfRetryingInALoop() {
    let (failed, effects) = switched([.framesWanted(true), .failed])
    #expect(effects == [.start])
    #expect(failed == .idle)
    #expect(switched([.framesWanted(true)], from: failed).1 == [.start])
  }

  @Test func everySequenceEndsWithTheStreamMatchingTheLastDemandOnceStepsFinish() {
    let demands: [[Bool]] = [[true], [true, false], [false, true, true], [true, false, true, false, true]]
    demands.forEach { wanted in
      let settled = wanted.reduce(StreamSwitch.idle) { state, demand in finish(state.step(.framesWanted(demand)).0) }
      #expect(settled.phase == (wanted.last == true ? .running : .stopped))
    }
  }
}

func finish(_ state: StreamSwitch) -> StreamSwitch {
  switch state.phase {
  case .starting: finish(state.step(.started).0)
  case .stopping: finish(state.step(.stopped).0)
  case .stopped, .running: state
  }
}
