# Molecular animation data

`2ity.json` contains a compact coordinate subset from [RCSB PDB entry 2ITY](https://www.rcsb.org/structure/2ITY), the EGFR kinase domain bound to gefitinib (Iressa).

Source: [2ITY PDB coordinates](https://files.rcsb.org/download/2ITY.pdb). Chain A C-alpha atoms and HELIX/SHEET annotations form the backbone; residue IRE supplies ligand heavy atoms and CONECT supplies 34 unique bonds. Links across missing backbone coordinates are omitted. Coordinates retain the original angstrom units. Backbone point format is `[x,y,z,secondary]` (0 loop, 1 helix, 2 sheet); ligand points use `[x,y,z,element]` (0 carbon, 1 nitrogen, 2 oxygen, 3 halogen).

The ambient display rotates this crystal structure; it does not calculate docking poses or affinity. Mol* and RCSB PDB molecular representations inspired the rendering. No Mol* code or rendered images are included. Coordinates are bundled, so the animation makes no network requests.

Structure citation: Yun et al., *Cancer Cell* 11, 217 (2007), [doi:10.1016/j.ccr.2006.12.017](https://doi.org/10.1016/j.ccr.2006.12.017). PDB DOI: [10.2210/pdb2ITY/pdb](https://doi.org/10.2210/pdb2ITY/pdb). PDB archive data are [CC0](https://www.rcsb.org/pages/policies#usage).
