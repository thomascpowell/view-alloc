.PHONY: paper benchmark clean

paper: paper/paper.typ paper/plots.typ
	typst compile --root . paper/paper.typ paper/paper.pdf

benchmark:
	sudo ./benchmarks/locality.py
	sudo ./benchmarks/race.py

clean:
	rm -f paper/paper.pdf
	rm -rf benchmarks/data
