import Darwin

public enum HostClock {
  public static func nowMicros() -> UInt64 {
    clock_gettime_nsec_np(CLOCK_UPTIME_RAW) / 1000
  }

  public static func micros(machTime: UInt64) -> UInt64 {
    let scale = timebase
    return machTime / 1000 * UInt64(scale.numer) / UInt64(scale.denom)
  }

  public static func ageMicros(sinceMachTime machTime: UInt64) -> UInt64 {
    let then = micros(machTime: machTime)
    let now = nowMicros()
    return now >= then ? now - then : 0
  }

  private static let timebase: mach_timebase_info_data_t = {
    var info = mach_timebase_info_data_t()
    mach_timebase_info(&info)
    return info
  }()
}
