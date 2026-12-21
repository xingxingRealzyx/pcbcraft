use super::{Loaded, json, load_text};
use crate::design::parts::{builder, mapping};
use sha2::{Digest, Sha256};
use std::fs;

// Synthetic Pro JSON Lines. IDs, origin and pad order are intentionally
// non-standard. A type lookup by layer *number* would give the wrong side.
const SYMBOL: &str = r#"["DOCTYPE","SYMBOL","1.1"]
["HEAD",{"symbolType":2,"originX":5,"originY":40}]
["PART","Port.1",{"BBOX":[-5,50,15,30]}]
["ATTR","design","","Designator","J?"]
["ATTR","a","first","NAME","A"]
["ATTR","b","first","NUMBER","1"]
["PIN","first",1,1,5,20,10,90,null,3,0]
["PIN","second",1,null,25,50,10,180,null,0,0]
["ATTR","c","second","Pin Name","B"]
["ATTR","d","second","Pin Number","2"]
["ATTR","e","second","Pin Type","OUT"]
"#;
const LAND: &str = r#"["DOCTYPE","FOOTPRINT","1.8"]
["LAYER",0,"TOP"]
["LAYER",1,"BOTTOM"]
["LAYER",9,"MULTI"]
["LAYER",8,"TOP_SILK"]
["LAYER",7,"TOP_PASTE_MASK"]
[]
["ATTR","n",0,"",8,null,null,"Footprint","CONN"]
["PAD","l",0,"",1,"2",200,250,-90,null,["RECT",60,40,25],[],0.005,0,90,1,0,null,2,null,-1,0]
["PAD","m",0,"",9,"1",0,150,90,["SLOT",20,40],["OVAL",60,30],[],0,0,90,1,0,2,2,null,null,0]
["PAD","s",0,"",0,"1",0,250,0,["ROUND",0,0],["RECT",80,80,0],[],0,0,0,1,0,1,null,0,null,0]
["PAD","np",0,"",9,"",200,150,0,["ROUND",20,20],["ELLIPSE",20,20],[],0,0,0,0,0,null,null,null,null,0]
["CANVAS",100,200,"mm"]
"#;
fn valid(sym: &str, land: &str) -> bool {
    load_text(&json!({}), sym, land, json!({}), json!({})).is_ok()
}

#[test]
fn standalone_pro_file_scaling_origins_margins_and_hashes() {
    let root = tempfile::tempdir().unwrap();
    let sym = root.path().join("symbol.ESYM");
    let fp = root.path().join("land.efoo");
    let raw = format!("\u{feff}{}", SYMBOL.replace('\n', "\r\n"));
    fs::write(&sym, &raw).unwrap();
    fs::write(&fp, LAND).unwrap();
    let params = json!({"symbol_path":sym,"footprint_path":fp,"part_id":"CONN"});
    let Loaded::Part(part) = super::super::load(&params).unwrap() else {
        panic!()
    };
    assert_eq!(part.name, "Port");
    assert_eq!(part.prefix, "J");
    let pins = &part.symbol["pins"];
    assert_eq!(pins[0]["connection_xy"], json!([0., -5.08]));
    assert_eq!(pins[0]["body_xy"], json!([0., -2.54]));
    assert_eq!(pins[0]["clock"], true);
    assert_eq!(pins[0]["inverted"], true);
    assert_eq!(pins[1]["body_xy"], json!([2.54, 2.54]));
    assert_eq!(pins[1]["electrical_type"], "output");
    assert_eq!(part.land["footprint_id"], "CONN");
    let pads = &part.land["pads"];
    assert_eq!(pads[0]["layer"], "bottom_copper");
    assert_eq!(pads[0]["rotation"], 270);
    assert_eq!(pads[0]["roundrect_rratio"], 250_000);
    assert_eq!(pads[0]["solder_paste_margin"], -25_400);
    assert_eq!(pads[0]["solder_mask_margin"], 50_800);
    assert_eq!(pads[0]["xy_mm"], json!([2.54, 1.27]));
    assert_eq!(pads[1]["xy_mm"], json!([-2.54, -1.27]));
    assert_eq!(pads[1]["drill_x_mm"], json!(1.016));
    assert_eq!(pads[1]["drill_y_mm"], json!(0.508));
    assert_eq!(pads[2]["id"], "1@2");
    assert_eq!(pads[3]["mount"], "np_thru_hole");
    assert_eq!(mapping(&part, None).unwrap().len(), 3);
    let bundle = builder::candidate(&params).unwrap();
    let origin = &bundle["manifest"]["part"]["origin"];
    assert_eq!(origin["format"], "easyeda-pro");
    assert_eq!(
        origin["inputs"]["symbol"]["source_sha256"],
        format!("{:x}", Sha256::digest(raw.as_bytes()))
    );
    assert_eq!(
        origin["inputs"]["land"]["source_sha256"],
        format!("{:x}", Sha256::digest(LAND.as_bytes()))
    );
}

#[test]
fn no_implicit_renumbering_missing_attributes_or_multi_units() {
    assert!(valid(SYMBOL, LAND));
    for bad in [
        SYMBOL.replace("Pin Number", "NAME"),
        SYMBOL.replace("\"Pin Number\",\"2\"", "\"Pin Number\",\"1\""),
        SYMBOL.replace("\"first\",1,1", "\"first\",1,9"),
        SYMBOL.replace("\"second\",1,null", "\"second\",1,1"),
        SYMBOL.replace("symbolType\":2", "symbolType\":18"),
        SYMBOL.replace("10,90,null", "10,45,null"),
        format!("{SYMBOL}[\"PART\",\"Port.2\"]"),
        format!("{SYMBOL}[\"DOCTYPE\",\"SYMBOL\",\"1.1\"]"),
    ] {
        assert!(!valid(&bad, LAND), "{bad}");
    }
}

#[test]
fn reject_unrepresentable_padstack_holes_or_manufacturing_graphics() {
    for bad in [
        LAND.replace("1,\"BOTTOM\"", "1,\"TOP_PASTE_MASK\""),
        LAND.replace("9,\"MULTI\"", "99,\"MULTI\""),
        LAND.replace("0,\"TOP\"", "1,\"TOP\""),
        LAND.replace("60,30],[],0", "60,30],[],1"),
        LAND.replace("60,30],[],0,0,90", "60,30],[],0,0,45"),
        LAND.replace("0,2,2,null,null", "0,2,1,null,null"),
        LAND.replace("null,-1,0", "null,-3937,0"),
        LAND.replace("60,40,25],[]", "60,40,25],[[0,1]]"),
        LAND.replace("OVAL", "POLY"),
        LAND.replace("\"SLOT\",20,40", "\"SLOT\",20,70"),
        format!("{LAND}[\"FILL\",\"p\",0,\"\",7,0.2,0,[],0]"),
        format!("{LAND}[\"POLY\",\"p\",0,\"\",0,2,[],0]"),
        format!("{LAND}[\"REGION\",\"p\",0,8,0,7,[]]"),
        format!("{LAND}[\"DOCTYPE\",\"PCB\",\"1.8\"]"),
    ] {
        assert!(!valid(SYMBOL, &bad), "{bad}");
    }
}
