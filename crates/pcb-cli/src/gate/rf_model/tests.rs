use super::{Value, artwork, clip, export, json};

// Coordinates straddle zero; the two triangles have opposite winding. The
// vertical probe straddles their diagonal. Board translation and winding
// normalization must not open up a seam under that probe.
fn fixture() -> (Value, Value) {
    let board = json!({"data":{
        "layers":[
            {"name":"F.Cu","z_nm":0,"copper_nm":35_000,"er":4.0},
            {"name":"B.Cu","z_nm":800_000,"copper_nm":35_000,"er":4.3}
        ],
        "board_thickness_nm":800_000,
        "objects":[
            {"type":"outline","points":[[-5_000_000,-4_000_000],[5_000_000,-4_000_000],[5_000_000,4_000_000],[-5_000_000,4_000_000]]},
            {"type":"zone","layer":"B.Cu","net":"REF","filled":true,"filled_polygons":[
                [[-4_000_000,-3_500_000],[4_000_000,-3_500_000],[4_000_000,3_500_000]],
                [[-4_000_000,-3_500_000],[-4_000_000,3_500_000],[4_000_000,3_500_000]]
            ]},
            {"type":"footprint","name":"X9","id":"f"},
            {"type":"pad","mount":"smd","shape":"rect","name":"X9-1","parent":"f","x":0,"y":0,"w":300_000,"h":400_000,"layer":"Top Layer","net":"Radiator"},
            {"type":"pad","mount":"smd","shape":"oval","name":"X9-2","parent":"f","x":1_800_000,"y":0,"w":800_000,"h":500_000,"rotation":90,"layer":"F.Cu","net":"REF"},
            {"type":"track","x":0,"y":0,"x2":-2_000_000,"y2":2_000_000,"width":220_000,"layer":"F.Cu","net":"Radiator"},
            {"type":"via","diameter":500_000,"drill":250_000,"x":1_800_000,"y":0,"layer":"F.Cu","end_layer":"B.Cu","net":"REF"},
            {"type":"pad","name":"M1","mount":"np_thru_hole","x":4_500_000,"y":0,"drill":500_000,"layer":"F.Cu"}
        ]
    }});
    let case = json!({"net":"Radiator","signal_pad":"X9-1","reference_pad":"X9-2","start_mhz":800.0,"stop_mhz":1000.0,"target_mhz":900.0,"points":21,"reference_ohm":75.0,"mesh":"standard","port_width_mm":0.2,"loss_tangent":0.015});
    (board, case)
}

#[test]
fn translates_real_stack_port_and_barrels_together() {
    let (board, case) = fixture();
    let (m, notes) = export(&board, &case).unwrap();
    assert_eq!(m["substrate"]["reference_depth_mm"], 0.8);
    assert_eq!(m["substrate"]["width_mm"], 10.0);
    assert_eq!(m["fabrication"]["dielectrics"][0]["er"], 4.3);
    assert_eq!(m["fabrication"]["copper"]["thickness_um"], 35.0);
    assert_eq!(m["port_mm"], json!([5.0, 4.0]));
    assert_eq!(m["vias_mm"], json!([[6.8, 4.0, 0.25, 0.0, 0.8]]));
    assert_eq!(m["z0_ohm"], 75.0);
    assert_eq!(m["layers"][1]["polygons"].as_array().unwrap().len(), 1);
    assert_eq!(m["layers"][0]["polygons"].as_array().unwrap().len(), 2);
    assert_eq!(notes["port"]["reference_layer"], "B.Cu");
    assert_eq!(notes["copper"]["source_objects"]["npth"], 1);
    assert_eq!(notes["rectangular_substrate_approximation"], false);
    assert_eq!(notes["modeled_components"], 0);
    assert_eq!(export(&board, &case).unwrap(), (m, notes));
}

#[test]
fn rejects_stale_copper_wrong_net_and_partially_supported_drive() {
    let (mut board, mut case) = fixture();
    case["net"] = json!("REF");
    assert!(export(&board, &case).is_err());
    case["net"] = json!("Radiator");
    case["reference_layer"] = json!("F.Cu");
    assert!(export(&board, &case).is_err());
    case["reference_layer"] = json!("B.Cu");
    let objects = &mut board["data"]["objects"];
    objects[1]["filled"] = json!(false);
    assert!(export(&board, &case).is_err());
    board["data"]["objects"][1]["filled"] = json!(true);
    board["data"]["objects"][1]["filled_polygons"]
        .as_array_mut()
        .unwrap()
        .pop();
    assert!(export(&board, &case).is_err());
}

#[test]
fn components_bound_to_fitted_pads_and_not_an_invented_location() {
    let (mut board, mut case) = fixture();
    case["components"] = json!([{"reference":"X9","r_ohm":0.0,"l_nh":1.5,"c_pf":0.0}]);
    let (m, notes) = export(&board, &case).unwrap();
    assert_eq!(m["components"][0]["a_mm"], json!([5.0, 4.0]));
    assert_eq!(m["components"][0]["b_mm"], json!([6.8, 4.0]));
    assert_eq!(m["components"][0]["l_nh"], 1.5);
    assert_eq!(notes["modeled_components"], 1);
    board["data"]["objects"][2]["dnp"] = json!(true);
    assert!(export(&board, &case).is_err());
}

#[test]
fn respects_blind_vias_unflashed_inner_lands_and_cutouts() {
    let (mut board, mut case) = fixture();
    let data = &mut board["data"];
    data["layers"] = json!([
        {"name":"F.Cu","z_nm":0,"copper_nm":35_000},
        {"name":"In1.Cu","z_nm":125_000,"copper_nm":18_000,"er":3.8},
        {"name":"In2.Cu","z_nm":675_000,"copper_nm":18_000,"er":4.1},
        {"name":"B.Cu","z_nm":800_000,"copper_nm":35_000,"er":3.8}
    ]);
    data["objects"][6]["end_layer"] = json!("In1.Cu");
    data["objects"][1]["layer"] = json!("In1.Cu");
    let plane = data["objects"].as_array_mut().unwrap();
    plane.push(json!({"type":"pad","shape":"circle","mount":"thru_hole","layers":["F&B.Cu"],"w":800_000,"h":800_000,"drill":450_000,"x":3_000_000,"y":2_000_000}));
    plane.push(
        json!({"type":"zone","net":"Aux","filled":true,"layer":"B.Cu","filled_polygons":[
            [[0,0],[2_000_000,0],[2_000_000,200_000],[0,200_000]],
            [[0,200_000],[200_000,200_000],[200_000,800_000],[0,800_000]],
            [[1_800_000,200_000],[2_000_000,200_000],[2_000_000,800_000],[1_800_000,800_000]],
            [[0,800_000],[2_000_000,800_000],[2_000_000,1_000_000],[0,1_000_000]]
        ]}),
    );
    case["reference_layer"] = json!("In1.Cu");
    let (model, notes) = export(&board, &case).unwrap();
    assert_eq!(model["substrate"]["reference_depth_mm"], 0.125);
    assert_eq!(model["vias_mm"][0], json!([6.8, 4.0, 0.25, 0.0, 0.125]));
    assert_eq!(model["vias_mm"][1], json!([8.0, 6.0, 0.45, 0.0, 0.8]));
    assert_eq!(model["layers"][2]["polygons"], json!([]));
    let bottom = model["layers"][3]["polygons"].as_array().unwrap();
    assert_eq!(bottom.len(), 2);
    assert_eq!(
        bottom
            .iter()
            .filter(|o| !o["holes"].as_array().unwrap().is_empty())
            .count(),
        1
    );
    assert_eq!(notes["uniform_copper_approximation"], true);
}

#[test]
fn fail_closed_on_unrepresented_copper() {
    let (mut board, case) = fixture();
    board["data"]["objects"][3]["shape"] = json!("roundrect");
    board["data"]["objects"][3]["rotation"] = json!(45);
    assert!(export(&board, &case).is_ok());
    board["data"]["objects"][3]["drill_offset_x"] = json!(10_000);
    assert!(export(&board, &case).is_err());
    board["data"]["objects"][3]["drill_offset_x"] = json!(0);
    board["data"]["objects"]
        .as_array_mut()
        .unwrap()
        .push(json!({"type":"text","layer":"F.Cu"}));
    assert!(export(&board, &case).is_err());
}

#[test]
fn rotated_polygon_land_uses_real_copper_for_rf_clearance() {
    let mut pad = json!({"type":"pad","shape":"polygon","mount":"smd","rotation":90,
        "x":100,"y":200,"w":40,"h":20,"polygon_nm":[[-20,-10],[20,-10],[20,0],[10,10],[-20,10]]});
    let copper = artwork::land(&pad).unwrap();
    assert_eq!(copper.len(), 5);
    assert!(copper.contains(&clip::Point64::new(90, 210)));
    assert!(!copper.contains(&clip::Point64::new(90, 220)));
    pad["w"] = json!(41);
    assert!(artwork::land(&pad).is_err());
}
