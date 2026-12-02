#import "@preview/lilaq:0.5.0" as lq

#let median(xs) = {
  let s = xs.sorted()
  let n = s.len()
  if calc.rem(n, 2) == 1 {
    s.at(calc.quo(n, 2))
  } else {
    (s.at(calc.quo(n, 2) - 1) + s.at(calc.quo(n, 2))) / 2
  }
}

#let spread(x, n, width: 0.22) = {
  if n <= 1 { (x,) } else {
    range(n).map(i => x + (i / (n - 1) - 0.5) * width)
  }
}

#let compare_plot(a, b, labels: ("a", "b"), ylabel: none) = {
  let med_a = median(a)
  let med_b = median(b)
  let ymax = calc.max(..a, ..b) * 1.18

  lq.diagram(
    width: 100%,
    height: 4.5cm,
    ylabel: ylabel,
    xlim: (-0.6, 1.6),
    ylim: (0, ymax),
    xaxis: (
      ticks: ((0, labels.at(0)), (1, labels.at(1))),
      subticks: none,
      mirror: false,
    ),
    yaxis: (
      subticks: none,
      mirror: false,
    ),
    grid: (stroke: 0.5pt + rgb("#eeeeee")),
    lq.bar(
      (0, 1),
      (med_a, med_b),
      width: 0.45,
      fill: rgb("#eeeeee"),
      stroke: 0.5pt + black,
    ),
    lq.scatter(
      spread(0, a.len()) + spread(1, b.len()),
      a + b,
      size: 5pt,
      color: black,
      stroke: none,
    ),
  )
}

#let locality_plot() = {
  let rows = csv("../benchmarks/data/locality.csv").slice(1)
  let good = rows.map(r => float(r.at(1)))
  let bad = rows.map(r => float(r.at(2)))
  compare_plot(
    bad,
    good,
    labels: ([Bad], [Good]),
    ylabel: [Hot pages / epoch],
  )
}

#let race_plot() = {
  let rows = csv("../benchmarks/data/race.csv").slice(1)
  let baseline = rows.map(r => float(r.at(1)))
  let profiled = rows.map(r => float(r.at(2)))
  compare_plot(
    baseline,
    profiled,
    labels: ([Unprofiled], [Profiled]),
    ylabel: [Runtime (s)],
  )
}
