Bind poses multiply on export. Each export round trip of a model with an extra skin layer adds a bind pose (2 in, 3 out). Extra layers are written without one (crates/optimize/src/export/deform.rs:302) and the FBX writer then adds one for each. bind_poses_survive stays ignored for that reason; single-layer skins like Triceratops are unaffected.

The default Winding wrap has no limit on what it makes: the wall model, 1,128 triangles in 94 objects, comes back as 8.6 million, and nothing says so before the run.
