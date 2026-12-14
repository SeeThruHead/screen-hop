import HopViewer
import Testing

@Suite struct Back {
  @Test func backAlwaysLeavesTheFullScreenViewerEvenWhenThePreviousAppIsStillActive() {
    #expect(BackPlan.steps(previous: .active) == [.leaveViewer])
    #expect(BackPlan.steps(previous: .gone) == [.leaveViewer])
  }

  @Test func backActivatesThePreviousAppOnlyAfterLeavingTheViewer() {
    #expect(BackPlan.steps(previous: .inactive) == [.leaveViewer, .activatePrevious])
  }
}
