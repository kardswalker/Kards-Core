//! Host primitives: the Rust counterpart of `kismet/sim/host_prims_a/b/c.py` and the Kismet library helpers.
//!
//! The Python host dispatches these by name (`MATHS['Add_IntInt']`); here the transpiler resolves the name to a numeric
//! id at emit time, so a primitive call is a match arm.

use crate::value::{Arena, Value};

/// Builtin ids used by the IR emitted so far. The Python emitter and this table must agree; `prims::ALL` is the census.
pub const ADD_INT_INT: u16 = 0;
pub const LESS_INT_INT: u16 = 1;
pub const EQUAL_EQUAL_NAME_NAME: u16 = 2;
pub const GREATER_INT_INT: u16 = 3;
pub const EQUAL_EQUAL_BYTE_BYTE: u16 = 4;
pub const IS_VALID: u16 = 5;
pub const GET_OPPOSITE_SIDE: u16 = 6;
pub const EQUAL_EQUAL_INT_INT: u16 = 7;
pub const NOT_PRE_BOOL: u16 = 8;
pub const BOOLEAN_AND: u16 = 9;
pub const BOOLEAN_OR: u16 = 10;
pub const LESS_EQUAL_INT_INT: u16 = 11;
pub const GREATER_EQUAL_INT_INT: u16 = 12;
pub const NOT_EQUAL_INT_INT: u16 = 13;
pub const ARRAY_GET: u16 = 14;
pub const ARRAY_LENGTH: u16 = 15;
pub const ARRAY_IS_EMPTY: u16 = 16;
pub const ARRAY_ADD: u16 = 17;
pub const IS_UNIT: u16 = 18;
pub const IS_ORDER: u16 = 19;
pub const IS_LOCATION: u16 = 20;
pub const IS_GOTCHA: u16 = 21;
pub const IS_LOCATED_ON_BOARD: u16 = 22;
pub const IS_WEATHER_CARD: u16 = 23;
pub const NOT_EQUAL_BYTE_BYTE: u16 = 24;
pub const IS_AIR_UNIT: u16 = 25;
pub const IS_SAME_SIDE_UNIT: u16 = 26;
pub const IS_SIDE_ACTIVE: u16 = 27;
pub const GET_TURN_NUMBER: u16 = 28;
pub const SUBTRACT_INT_INT: u16 = 29;
pub const ARRAY_IS_NOT_EMPTY: u16 = 30;
pub const ARRAY_CLEAR: u16 = 31;
pub const IS_INFANTRY: u16 = 32;
pub const IS_TANK: u16 = 33;
pub const IS_GROUND_UNIT: u16 = 34;
pub const IS_LOCATED_IN_DECK: u16 = 35;
pub const IS_LOCATED_IN_HAND: u16 = 36;
pub const IS_LOCATED_IN_DISCARD: u16 = 37;
pub const WHICH_CHOOSE_ONE: u16 = 38;
pub const GET_KREDIT_BY_SIDE: u16 = 39;
pub const SET_KREDIT_BY_SIDE: u16 = 40;
pub const GET_KREDIT_SLOT_BY_SIDE: u16 = 41;
pub const SET_KREDIT_SLOT_BY_SIDE: u16 = 42;
pub const GET_MAX_POSSIBLE_KREDITS: u16 = 43;
pub const GET_HQ_DEFENSE: u16 = 44;
pub const DAMAGE_HQ: u16 = 45;
pub const GET_DEFENSE: u16 = 46;
pub const SET_DEFENSE: u16 = 47;
pub const GET_ATTACK: u16 = 48;
pub const SET_ATTACK: u16 = 49;
pub const GET_MAX_DEFENSE: u16 = 50;
pub const SET_MAX_DEFENSE: u16 = 51;
pub const GET_RANGE: u16 = 52;
pub const SET_RANGE: u16 = 53;
pub const GET_CARDS_ON_BOARD_BY_SIDE: u16 = 54;
pub const GET_CARDS_IN_HAND_BY_SIDE: u16 = 55;
pub const GET_DECK_BY_SIDE: u16 = 56;
pub const DRAW_CARDS_FROM_DECK_BY_SIDE: u16 = 57;
pub const IS_DAMAGED: u16 = 58;
pub const CAMPAIGN_ADD_ATTACK: u16 = 59;
pub const CAMPAIGN_ADD_DEFENSE: u16 = 60;
pub const CAMPAIGN_ADD_AMBUSH: u16 = 61;
pub const CAMPAIGN_ADD_BLITZ: u16 = 62;
pub const CAMPAIGN_ADD_FURY: u16 = 63;
pub const CAMPAIGN_ADD_GUARD: u16 = 64;
pub const CAMPAIGN_ADD_MOBILIZE: u16 = 65;
pub const CAMPAIGN_ADD_SMOKESCREEN: u16 = 66;
pub const CAMPAIGN_REMOVE_MOBILIZE: u16 = 67;
pub const CAMPAIGN_REMOVE_SMOKESCREEN: u16 = 68;
pub const CAMPAIGN_INCREASE_HEAVY_ARMOR: u16 = 69;
pub const CAMPAIGN_SET_OP_COST: u16 = 70;
pub const CAMPAIGN_ADD_OP_COST: u16 = 71;
pub const CUSTOM_NAME1_HAS_ATTRIBUTE: u16 = 72;
pub const GET_CUSTOM_NAME2_ATTRIBUTES: u16 = 73;
pub const GET_SUPPORT_LINE_BY_SIDE: u16 = 74;
pub const GET_DECK_SIZE_BY_SIDE: u16 = 75;
pub const GET_HAND_SIZE_BY_SIDE: u16 = 76;
pub const GET_TOTAL_DEFENSE: u16 = 77;
pub const GET_ATTACK_TEMP_BUFF_AMOUNT: u16 = 78;
pub const IS_BUFFED_BY_CARD: u16 = 79;
pub const MAKE_CARD_VETERAN: u16 = 80;
pub const GET_EMPTY_TEXT: u16 = 81;
pub const GET_GAME_STATE: u16 = 82;
pub const GET_GAME_MODE: u16 = 83;
pub const REPORT_ERROR: u16 = 84;
pub const GET_STATIC_TEXT: u16 = 85;
pub const CAMPAIGN_ADD_KREDIT_COST: u16 = 86;
pub const GET_TOTAL_OPERATION_COST: u16 = 87;
pub const CAN_MOVE_AND_ATTACK_IN_THE_SAME_TURN: u16 = 88;
pub const JSON_MAKE_INT: u16 = 89;
pub const JSON_MAKE_STRING: u16 = 90;
pub const JSON_MAKE_BOOL: u16 = 91;
pub const JSON_MAKE_FLOAT: u16 = 92;
pub const JSON_MAKE_ARRAY: u16 = 93;
pub const JSON_MAKE_FIELD: u16 = 94;
pub const JSON_HAS_FIELD: u16 = 95;
pub const JSON_HAS_TYPED_FIELD: u16 = 96;
pub const JSON_REMOVE_FIELD: u16 = 97;
pub const CONV_JSON_OBJECT_TO_JSON_VALUE: u16 = 98;
pub const CONV_JSON_VALUE_TO_ARRAY: u16 = 99;

// --- T1: generic Kismet math / string / conversion / container library -------------------------------------------
// Semantics: `kismet/runtime/library.py` (MATHS / NATIVES) and the host helpers in `kismet/sim/host_prims_*.py`;
// the line numbers in the arms below are the reference. These are the engine-library primitives every module calls, so
// they unblock whole groups of functions at once.
pub const NOT_EQUAL_STRI_STRI: u16 = 100;
pub const CONV_INT_TO_STRING: u16 = 101;
pub const CONV_INT_TO_BOOL: u16 = 102;
pub const CONV_NAME_TO_STRING: u16 = 103;
pub const ARRAY_CONTAINS: u16 = 104;
pub const GET_ENUMERATOR_USER_FRIENDLY_NAME: u16 = 105;
pub const EQUAL_EQUAL_STR_STR: u16 = 106;
pub const MULTIPLY_INT_INT: u16 = 107;
pub const ARRAY_LAST_INDEX: u16 = 108;
pub const PRINT_STRING: u16 = 109;
pub const CLAMP: u16 = 110;
pub const MAX: u16 = 111;
pub const MIN: u16 = 112;
pub const CONV_JSON_VALUE_TO_INTEGER: u16 = 113;
pub const LEN: u16 = 114;
pub const CONV_JSON_VALUE_TO_BOOL: u16 = 115;
pub const GET_THE_OTHER_SIDE: u16 = 116;
pub const ARRAY_REMOVE: u16 = 117;
pub const ARRAY_ADD_UNIQUE: u16 = 118;
pub const CONV_JSON_VALUE_TO_STRING: u16 = 119;
pub const SELECT_INT: u16 = 120;
pub const TEXT_IS_EMPTY: u16 = 121;
pub const CONV_BYTE_TO_INT: u16 = 122;
pub const ARRAY_IS_VALID_INDEX: u16 = 123;
pub const NOT_EQUAL_NAME_NAME: u16 = 124;
pub const CONV_TEXT_TO_STRING: u16 = 125;
pub const CONV_STRING_TO_NAME: u16 = 126;
pub const DIVIDE_INT_INT: u16 = 127;
pub const ENUM_COMPARE_SIDE: u16 = 128;
pub const ENUM_COMPARE_CARD_LOCATION: u16 = 129;
pub const ENUM_COMPARE_FACTION: u16 = 130;
pub const IS_EMPTY: u16 = 131;
pub const ABS_INT: u16 = 132;
pub const BOOLEAN_NOR: u16 = 133;
pub const EQUAL_EQUAL_BOOL_BOOL: u16 = 134;
pub const EQUAL_EQUAL_STRI_STRI: u16 = 135;
pub const CONCAT_STR_STR: u16 = 136;
pub const CONV_INT_TO_TEXT: u16 = 137;
pub const IS_GAMEPLAY_TAG_VALID: u16 = 138;
pub const ARRAY_FIND: u16 = 139;
pub const ARRAY_REMOVE_ITEM: u16 = 140;
pub const ARRAY_APPEND: u16 = 141;
pub const ARRAY_INSERT: u16 = 142;
pub const MAKE_LITERAL_INT: u16 = 143;
pub const MAKE_LITERAL_BYTE: u16 = 144;
pub const MAKE_LITERAL_TEXT: u16 = 145;
pub const CONV_INT_TO_DOUBLE: u16 = 146;
pub const CONV_INT_TO_INT64: u16 = 147;
pub const SELECT_STRING: u16 = 148;
pub const EQUAL_EQUAL_DOUBLE_DOUBLE: u16 = 149;
pub const ARRAY_SET: u16 = 150;
pub const ARRAY_REVERSE: u16 = 151;
pub const ARRAY_IDENTICAL: u16 = 152;
pub const ARRAY_RESIZE: u16 = 153;
pub const PERCENT_INT_INT: u16 = 154;
pub const CONV_STRING_TO_INT: u16 = 155;
// P0 additions for the per-packet action dispatch (Lead's priority list): string/text helpers, double conversions and
// the map/set leaf operations.
pub const GET_TOTAL_ATTACK: u16 = 156;
pub const CONV_BOOL_TO_INT: u16 = 157;
pub const CONV_INT_TO_BYTE: u16 = 158;
pub const CONV_INT64_TO_INT: u16 = 159;
pub const CONV_STRING_TO_TEXT: u16 = 160;
pub const NOT_EQUAL_STR_STR: u16 = 161;
pub const EQUAL_EQUAL_TEXT_TEXT: u16 = 162;
pub const STRING_IS_EMPTY: u16 = 163;
pub const TO_LOWER: u16 = 164;
pub const F_MOD: u16 = 165;
pub const F_TRUNC: u16 = 166;
pub const LEFT_CHOP: u16 = 167;
pub const RIGHT_CHOP: u16 = 168;
pub const CONV_DOUBLE_TO_STRING: u16 = 169;
pub const MAP_FIND: u16 = 170;
pub const MAP_CLEAR: u16 = 171;
pub const MAP_ADD: u16 = 172;
pub const MAP_KEYS: u16 = 173;
pub const MAP_VALUES: u16 = 174;
pub const MAP_IS_NOT_EMPTY: u16 = 175;
pub const MAP_CONTAINS: u16 = 176;
pub const MAP_LENGTH: u16 = 177;
pub const MAP_IS_EMPTY: u16 = 178;
pub const MAP_REMOVE: u16 = 179;
pub const SET_CONTAINS: u16 = 180;
pub const SET_CLEAR: u16 = 181;
pub const SET_TO_ARRAY: u16 = 182;
pub const SET_ADD: u16 = 183;
pub const SET_REMOVE: u16 = 184;
pub const SET_LENGTH: u16 = 185;
pub const SET_IS_NOT_EMPTY: u16 = 186;
// T2: card-bound helpers from host_prims_a/b.py, plus the explicit no-op logger the Python host implements.
pub const DIRECT_CLIENT_LOGGER: u16 = 187;
pub const IS_UNREVEALED_COVERT_CARD: u16 = 188;
pub const HAS_CUSTOM_ABILITY: u16 = 189;
pub const IS_VETERAN: u16 = 190;
pub const HAS_CUSTOM_ABILITY_FROM_CARD: u16 = 191;
pub const GET_HAS_GAMEPLAY_TAG: u16 = 192;
pub const GET_HAS_FURY: u16 = 193;
pub const GET_HAS_GUARD: u16 = 194;
pub const GET_HAS_BLITZ: u16 = 195;
pub const GET_HAS_SMOKESCREEN: u16 = 196;
pub const GET_HAS_AMBUSH: u16 = 197;
pub const GET_HAS_SHOCK: u16 = 198;
pub const GET_HAS_IMMUNE: u16 = 199;
pub const HAS_ACTIVE_PINCER_EFFECT: u16 = 200;
pub const GET_HAS_MOBILIZE: u16 = 201;
pub const HAS_BOND: u16 = 202;
pub const GET_HAS_ALPINE: u16 = 203;
pub const IS_EXILE: u16 = 204;
pub const HAS_CANT_ATTACK: u16 = 205;
pub const HAS_CANT_ATTACK_TYPE: u16 = 206;
pub const HAS_CANT_BE_ATTACKED_BY: u16 = 207;
pub const GET_AND_DECRYPT_KREDIT: u16 = 208;
pub const GET_TOTAL_KREDIT_COST: u16 = 209;
pub const GET_AND_DECRYPT_ATTACK: u16 = 210;
pub const IS_FORECAST_CARD: u16 = 211;
// T2 batch 4: the encrypt/decrypt pair for card numbers and the custom-name suffix bookkeeping.
pub const SET_AND_ENCRYPT_DEFENSE: u16 = 212;
pub const GET_AND_DECRYPT_DEFENSE: u16 = 213;
pub const SET_AND_ENCRYPT_KREDIT: u16 = 214;
pub const GET_TOTAL_HEAVY_ARMOR: u16 = 215;
pub const CUSTOM_NAME1_ADD: u16 = 216;
pub const CUSTOM_NAME1_REMOVE: u16 = 217;
pub const CUSTOM_NAME2_ADD: u16 = 218;
pub const CUSTOM_NAME2_REMOVE: u16 = 219;
// P0 follow-up requested by Lead: the reconnect check (falsy in the reference) and object identity comparisons.
pub const IS_RECONNECT_MATCH: u16 = 220;
pub const EQUAL_EQUAL_OBJECT_OBJECT: u16 = 221;
pub const NOT_EQUAL_OBJECT_OBJECT: u16 = 222;
// T2 batch 5: cheap leaf natives that surfaced once the emitter started passing receivers.
pub const FORMAT: u16 = 223;
pub const PARSE_INTO_ARRAY: u16 = 224;
pub const SET_STATIC_CAMPAIGN_NAME: u16 = 225;
pub const GET_STATIC_CAMPAIGN_NAME: u16 = 226;
pub const INITIALIZE_ENCRYPTION: u16 = 227;
pub const GET_ENCRYPTION_KEY: u16 = 228;
pub const INIT_STATIC_GAMEPLAY_TAGS: u16 = 229;
pub const SET_OBJECTIVE_COUNTER: u16 = 230;
pub const NOTIFER_STAR_COUNTER_CHANGED: u16 = 231;
pub const ON_CREATE_CARD: u16 = 232;
pub const COPY_DATA: u16 = 233;
pub const IS_EDITOR: u16 = 234;
pub const IS_OWNED_BY_CLIENT_SIDE: u16 = 235;
// T2 batch 6: leaf natives the key-entry reachability audit found on the live action paths.
pub const IS_ARTILLERY: u16 = 236;
pub const NOT_EQUAL_BOOL_BOOL: u16 = 237;
pub const SET_AND_ENCRYPT_ATTACK: u16 = 238;
pub const SET_AND_ENCRYPT_ATTACK_BUFF: u16 = 239;
pub const GET_AND_DECRYPT_ATTACK_BUFF: u16 = 240;
pub const CUSTOM_NAME2_HAS_ATTRIBUTE: u16 = 241;
pub const GET_TAG_NAME: u16 = 242;
pub const JSON_MAKE: u16 = 243;
pub const GET_OR_SPAWN_ACTOR: u16 = 244;
// P0 (Lead): the client random stream + the fields/leaf natives the live action paths still miss.
pub const MAKE_RANDOM_STREAM: u16 = 245;
pub const RANDOM_INTEGER_IN_RANGE_FROM_STREAM: u16 = 246;
pub const ARRAY_SHUFFLE_FROM_STREAM: u16 = 247;
pub const GET_AND_DECRYPT_KREDIT_BUFF: u16 = 248;
pub const GET_KREDIT_TEMP_BUFF_AMOUNT: u16 = 249;
pub const HAS_INTEL: u16 = 250;
pub const GET_INTEL: u16 = 251;
pub const HAS_ATTACK_LEFT: u16 = 252;
pub const IS_PINNED: u16 = 253;
pub const SHOULD_GOTCHA_TRIGGER: u16 = 254;
pub const GET_CARDS_BUFFED_BY_THIS_CARD: u16 = 255;
pub const IS_BOMBER: u16 = 256;
pub const GET_FRAME_COUNT: u16 = 257;
pub const GET_OBJECT_CLASS: u16 = 258;
pub const MATCHES_TAG: u16 = 259;
pub const CONV_JSON_VALUE_TO_OBJECT: u16 = 260;
pub const CONV_JSON_OBJECT_TO_STRING: u16 = 261;
// P1 (Lead): T3 natives the Python reference misses too; all answer the reference's lenient null.
pub const GET_ALL_ACTORS_OF_CLASS: u16 = 262;
pub const GET_ALL_WIDGETS_OF_CLASS: u16 = 263;
pub const GET_ACTOR_OF_CLASS: u16 = 264;
pub const GET_PLAYER_CONTROLLER: u16 = 265;
pub const GET_ENGINE_SUBSYSTEM: u16 = 266;
pub const LOAD_GAME_FROM_SLOT: u16 = 267;
pub const CREATE_SAVE_GAME_OBJECT: u16 = 268;
pub const GET_GAME_INSTANCE: u16 = 269;
pub const GET_GAME_INSTANCE_SUBSYSTEM: u16 = 270;
pub const IS_ANTI_AIR: u16 = 271;
pub const SET_AND_ENCRYPT_KREDIT_BUFF: u16 = 272;
pub const IS_VALID_CLASS: u16 = 273;
pub const REMOVE_GAMEPLAY_TAG: u16 = 274;
pub const GET_ENUMERATOR_VALUE_FROM_INDEX: u16 = 275;
pub const SPLIT: u16 = 276;
pub const GET_VALID_VALUE: u16 = 277;
pub const IS_FIGHTER: u16 = 278;
pub const BRANCH_ON_PROVIDER_WITH_EDITOR_TEST_SUPPORT: u16 = 279;
pub const SAVE_GAME_TO_SLOT: u16 = 280;
pub const MAKE_TRANSFORM: u16 = 281;
pub const BRANCH_ON_CONFIGURATION: u16 = 282;
pub const GET_STRING: u16 = 283;
pub const LOG_ERROR: u16 = 284;
pub const STARTS_WITH: u16 = 285;
pub const GET_STATIC_TYPE: u16 = 286;
pub const GET_STATIC_KREDITS: u16 = 287;
pub const DIVIDE_DOUBLE_DOUBLE: u16 = 288;
pub const GET_INT: u16 = 289;
pub const GET_BOOL: u16 = 290;
pub const STACK_TRACE: u16 = 291;
pub const PRINT_TEXT: u16 = 292;
pub const REPLACE: u16 = 293;
pub const GET_TIME_SECONDS: u16 = 294;
pub const GET_REAL_TIME_SECONDS: u16 = 295;
pub const MULTIPLY_DOUBLE_DOUBLE: u16 = 296;
pub const ENDS_WITH: u16 = 297;
pub const CONV_STRING_TO_JSON_OBJECT: u16 = 298;
pub const GET_COMBAT_KEYWORDS: u16 = 299;
pub const BEGIN_DEFERRED_ACTOR_SPAWN_FROM_CLASS: u16 = 300;
pub const DATE_TIME_FROM_STRING: u16 = 301;
pub const TRY_GET_DECK_CODE_FROM_CARD_TYPE: u16 = 302;
pub const STRING_EXPLODE: u16 = 303;
pub const GREATER_DATE_TIME_DATE_TIME: u16 = 304;
pub const CREATE: u16 = 305;
pub const K2_CLEAR_AND_INVALIDATE_TIMER_HANDLE: u16 = 306;
pub const GET_DATA_TABLE_ROW_NAMES: u16 = 307;
pub const BRANCH_ON_PLATFORM_TYPE: u16 = 308;
pub const IS_CONSOLE: u16 = 309;
pub const HAS_ROLE: u16 = 310;
pub const GET_STATIC_FACTION: u16 = 311;
pub const ADD_CHILD_TO_VERTICAL_BOX: u16 = 312;
pub const ADD_VECTOR_VECTOR: u16 = 313;
pub const SUBTRACT_DOUBLE_DOUBLE: u16 = 314;
pub const RANDOM_FLOAT_IN_RANGE: u16 = 315;
pub const HAS_MOVEMENT_LEFT: u16 = 316;
pub const IS_INPUT_KEY_DOWN: u16 = 317;
// Lead-requested A 档：CardDb 接线后可以按真实语义实现的静态卡/数据表原生。
pub const GET_STATIC_CARD: u16 = 318;
pub const IS_CHOOSE_ONE_CARD: u16 = 319;
pub const SPAWN_OBJECT: u16 = 320;
pub const GET_HAS_VETERAN_UPGRADE: u16 = 321;
pub const RESET_CARD_ATTRIBUTES: u16 = 322;
pub const GET_FACTION_ENUM: u16 = 323;
pub const SET_REMOVE_ITEMS: u16 = 324;
pub const GET_DATA_TABLE_ROW_FROM_NAME: u16 = 325;
pub const GET_STATIC_VETERAN_UPGRADE: u16 = 326;
pub const MULTIPLY_INT_FLOAT: u16 = 327;
pub const FINISH_SPAWNING_ACTOR: u16 = 328;
pub const GET_VIEWPORT_SIZE: u16 = 329;
pub const LESS_DATE_TIME_DATE_TIME: u16 = 330;
pub const TRY_GET_CARD_TYPE_FROM_DECK_CODE: u16 = 331;
pub const SET_PLAYING_SIDE: u16 = 332;
pub const GET_CLIENT_SIDE_INFO: u16 = 333;
pub const IS_CLIENT_PLAYING: u16 = 334;
pub const BREAKVECTOR2D: u16 = 335;
pub const ADD_DOUBLEDOUBLE: u16 = 336;
pub const GETCURRENTCULTURE: u16 = 337;
pub const MULTIPLYMULTIPLY_FLOATFLOAT: u16 = 338;
pub const GREATER_DOUBLEDOUBLE: u16 = 339;
pub const ISMOBILE: u16 = 340;
pub const SETNAMEPROPERTYBYNAME: u16 = 341;
pub const MAKEVECTOR: u16 = 342;
pub const BREAKVECTOR: u16 = 343;
pub const K2_GETCOMPONENTLOCATION: u16 = 344;
pub const GETTRANSFORM: u16 = 345;
pub const K2_GETACTORLOCATION: u16 = 346;
pub const CREATECOPY: u16 = 347;
pub const DELAY: u16 = 348;
pub const SETUPSIDESINBATTLE: u16 = 349;
pub const SETSESSION: u16 = 350;
pub const GETJSONARRAY: u16 = 351;
pub const GETCARDBACKASSET: u16 = 352;
pub const GETINPUTTOUCHSTATE: u16 = 353;
pub const CARDEFFECTTOEFFECTBAR: u16 = 354;
pub const GETCURRENTACTIONID: u16 = 355;
pub const ADDACTIONWITHSUB: u16 = 356;
pub const FMIN: u16 = 357;
pub const JOINSTRINGARRAY: u16 = 358;
pub const SETISRECONECTING: u16 = 359;
pub const ISCHECKED: u16 = 360;
pub const GETUSERWIDGETOBJECT: u16 = 361;
pub const FCEIL: u16 = 362;
pub const RIGHT: u16 = 363;
pub const CONTAINS: u16 = 364;
pub const CONV_BOOLTOSTRING: u16 = 365;
pub const APPLYGAMEPLAYEFFECT: u16 = 366;
pub const SETEXTRAPLAYTRIGGERS: u16 = 367;
pub const GETSTATICCARDSET: u16 = 368;
pub const DOESEFFECTTAGEXIST: u16 = 369;
pub const MINOFINTARRAY: u16 = 370;
pub const MAKEGAMEPLAYTAGCONTAINERFROMARRAY: u16 = 371;
pub const UPDATEEXTRAPLAYTRIGGERS: u16 = 372;
pub const REMOVEGAMEPLAYEFFECTBYINSTIGATOR: u16 = 373;
pub const INITIALIZEGAMESTATE: u16 = 374;
pub const SETBOOLPROPERTYBYNAME: u16 = 375;
pub const GETALLCHILDRENGAMEPLAYTAGSASSTRINGS: u16 = 376;
pub const SETVISIBILITY: u16 = 377;
pub const ISINVIEWPORT: u16 = 378;
pub const GETGAMEUSERSETTINGS: u16 = 379;
pub const PLAYANIMATION: u16 = 380;
pub const RESETMATCHVARIABLE: u16 = 381;
pub const ISVISIBLE: u16 = 382;
pub const ADDTOVIEWPORT: u16 = 383;
pub const CONV_BOOLTOBYTE: u16 = 384;
pub const GETHUD: u16 = 385;
pub const GETATTACHEDACTORS: u16 = 386;
pub const REPLACEINLINE: u16 = 387;
pub const GETPLAYERLIBRARY: u16 = 388;
pub const FROMSECONDS: u16 = 389;
pub const GETPRIMARYASSETIDLIST: u16 = 390;
pub const ISSIMULATINGINEDITOR: u16 = 391;
pub const MAKEBRUSHFROMMATERIAL: u16 = 392;
pub const MAKEBRUSHFROMTEXTURE: u16 = 393;
pub const GETCURRENTLEVELNAME: u16 = 394;
pub const ACTORHASTAG: u16 = 395;
pub const GETPROJECTVERSION: u16 = 396;
pub const GREATEREQUAL_DATETIMEDATETIME: u16 = 397;
pub const LESSEQUAL_DATETIMEDATETIME: u16 = 398;
pub const MAKEDATETIME: u16 = 399;
pub const GETABSOLUTESIZE: u16 = 400;
pub const LOADLANGUAGESETTINGS: u16 = 401;
pub const DOESSAVEGAMEEXIST: u16 = 402;
pub const SETDOUBLEPROPERTYBYNAME: u16 = 403;
pub const GETSUBSTRING: u16 = 404;
pub const ISVALIDINTERFACE: u16 = 405;
pub const HASACTIVECOUNTDOWNEFFECT: u16 = 406;
pub const GETRELATIVETRANSFORM: u16 = 407;
pub const SETSTRINGPROPERTYBYNAME: u16 = 408;
pub const DEPROJECTSCREENTOWORLD: u16 = 409;
pub const MAKEROTATOR: u16 = 410;
pub const GETONATTACKVISUALS: u16 = 411;
pub const LOADOTHERSETTINGS: u16 = 412;
pub const SETHIDDENINGAME: u16 = 413;
pub const FCLAMP: u16 = 414;
pub const GETOTHERSIDEINFO: u16 = 415;
pub const SELECTFLOAT: u16 = 416;
pub const ISCONNECTED: u16 = 417;
pub const ISDRAFTMATCH: u16 = 418;
pub const GETOPPONENTSIDEHANDLOCATION: u16 = 419;
pub const SELECTVECTOR: u16 = 420;
pub const MAKELITERALSTRING: u16 = 421;
pub const ISPLAYING: u16 = 422;
pub const BREAKTRANSFORM: u16 = 423;
pub const PLAYFROMSTART: u16 = 424;
pub const PROJECTWORLDTOSCREEN: u16 = 425;
pub const GETATTACHPARENT: u16 = 426;
pub const NOTEQUALEXACTLY_VECTOR2DVECTOR2D: u16 = 427;
pub const PROJECTWORLDLOCATIONTOSCREEN: u16 = 428;
pub const GETSTATICATTACK: u16 = 429;
pub const SETOBJECTPROPERTYBYNAME: u16 = 430;
pub const EQUALEQUAL_CLASSCLASS: u16 = 431;
pub const SETTEXTPROPERTYBYNAME: u16 = 432;
pub const ADDCARD: u16 = 433;
pub const GETDECKCODE: u16 = 434;
pub const GETSTRINGFROMCLIPBOARD: u16 = 435;
pub const BREAKDATETIME: u16 = 436;
pub const CONVERTCARDSETENUMTOSNAKECASE: u16 = 437;
pub const CHANGECARDBACK: u16 = 438;
pub const GETPLATFORMNAME: u16 = 439;
pub const CONV_BOOLTOTEXT: u16 = 440;
pub const GETPACKAMOUNTSINOFFER: u16 = 441;
pub const GETSTATICEXILEFACTION: u16 = 442;
pub const ENUMCOMPARETYPE: u16 = 443;
pub const GET_PLAYING_SIDE: u16 = 444;
pub const GET_CLIENT_SIDE: u16 = 445;
pub const GET_OPPONENT_SIDE: u16 = 446;

pub const LESS_DOUBLEDOUBLE: u16 = 447;
pub const GREATEREQUAL_DOUBLEDOUBLE: u16 = 448;
pub const SUBTRACT_VECTORVECTOR: u16 = 449;
pub const OPPONENTENDEDTURNVIATIMEOUT: u16 = 450;
pub const NEWTURN: u16 = 451;
pub const K2_SETTIMERDELEGATE: u16 = 452;
pub const MAKEVECTOR2D: u16 = 453;
pub const CONV_DOUBLETOVECTOR: u16 = 454;
pub const SETINTPROPERTYBYNAME: u16 = 455;
pub const PAUSE: u16 = 456;
pub const NOTEQUAL_TEXTTEXT: u16 = 457;
pub const RESETCOUNTERS: u16 = 458;
pub const HASANYTAGS: u16 = 459;
pub const ADD_DATETIMETIMESPAN: u16 = 460;
pub const GETOBJECTFROMPRIMARYASSETID: u16 = 461;
pub const LEFT: u16 = 462;
pub const CONV_OBJECTTOSOFTOBJECTREFERENCE: u16 = 463;
pub const UTCNOW: u16 = 464;
pub const SPAWNACTORINTOLEVEL: u16 = 465;
pub const NOTEQUAL_DATETIMEDATETIME: u16 = 466;
pub const GETCULTURESTRINGFORLANGUAGE: u16 = 467;
pub const LOCALTOVIEWPORT: u16 = 468;
pub const ISNUMERIC: u16 = 469;
pub const SETENCRYPTIONKEY: u16 = 470;
pub const ROUND: u16 = 471;
pub const SORTCARDSBYNAME: u16 = 472;
pub const GETALLACTORSWITHTAG: u16 = 473;
pub const LESS_BYTEBYTE: u16 = 474;
pub const MAPRANGECLAMPED: u16 = 475;
pub const FILTERUGCTEXT: u16 = 476;
pub const MULTIPLY_VECTORFLOAT: u16 = 477;
pub const NEARLYEQUAL_FLOATFLOAT: u16 = 478;
pub const COMPOSEROTATORS: u16 = 479;
pub const ABS: u16 = 480;
pub const SELECTROTATOR: u16 = 481;
pub const SPAWNSYSTEMATLOCATION: u16 = 482;
pub const DIVIDE_VECTOR2DVECTOR2D: u16 = 483;
pub const GETDISPLAYNAME: u16 = 484;
pub const GETSTATICDEFENSE: u16 = 485;
pub const CONV_SOFTOBJECTREFERENCETOOBJECT: u16 = 486;
pub const MAKELITERALNAME: u16 = 487;

pub const ENDTURN: u16 = 488;
pub const OPENLEVEL: u16 = 489;
pub const PLAYSOUNDATLOCATION: u16 = 490;
pub const LINETRACEMULTIFOROBJECTS: u16 = 491;
pub const GETSERVERTIME: u16 = 492;
pub const SUBTRACT_VECTOR2DVECTOR2D: u16 = 493;
pub const SPAWNSOUNDATLOCATION: u16 = 494;
pub const CONV_VECTORTOSTRING: u16 = 495;
pub const SETBYTEPROPERTYBYNAME: u16 = 496;
pub const ADD_VECTOR2DVECTOR2D: u16 = 497;
pub const GREATERGREATER_VECTORROTATOR: u16 = 498;
pub const VSIZE2D: u16 = 499;
pub const NEARLYEQUAL_TRANSFORMTRANSFORM: u16 = 500;
pub const SPAWNEMITTERATLOCATION: u16 = 501;
pub const CLASSISCHILDOF: u16 = 502;
pub const CONV_VECTOR2DTOSTRING: u16 = 503;
pub const MULTIPLY_VECTORVECTOR: u16 = 504;

pub const BREAKHITRESULT: u16 = 505;
pub const HASMATCHSTARTED: u16 = 506;
pub const GETKARDSASSETMANAGER: u16 = 507;
pub const LESSEQUAL_DOUBLEDOUBLE: u16 = 508;
pub const FMAX: u16 = 509;
pub const K2_SETACTORRELATIVEROTATION: u16 = 510;

pub const GETOBJECTNAME: u16 = 511;
pub const GETKARDMAP: u16 = 512;
pub const LOADASSET: u16 = 513;
pub const VLERP: u16 = 514;

pub const FINDSUBSTRING: u16 = 515;
pub const CONV_SOFTCLASSREFERENCETOCLASS: u16 = 516;
pub const GETORCREATEWIDGET: u16 = 517;
pub const GETACTORSCALE3D: u16 = 518;

pub const MAKETIMESPAN: u16 = 519;
pub const TOGGLETURNTIMER: u16 = 520;
pub const RANDOMFLOAT: u16 = 521;
pub const RETRIGGERABLEDELAY: u16 = 522;

pub const SETACTORSCALE3D: u16 = 523;
pub const NOTEQUAL_VECTORVECTOR: u16 = 524;

pub const ACTIVATE: u16 = 525;
pub const ADD_SUB_ACTION_DISCARD_CARD: u16 = 526;
pub const ADD_SUB_ACTION_MOVE_CARD_TO_NEW_LOCATION: u16 = 527;
pub const ADDACTIONWITHSUBANDSTATE: u16 = 528;
pub const ADDCHILDTOHORIZONTALBOX: u16 = 529;
pub const ADDCOMPONENT: u16 = 530;
pub const ADDSTATICCARD: u16 = 531;
pub const ADD_VECTORFLOAT: u16 = 532;
pub const ARRAY_RANDOM: u16 = 533;
pub const BATTLE_ASPECT_SIZE_FACTOR: u16 = 534;
pub const BREAKROTATOR: u16 = 535;
pub const CANENDTURN: u16 = 536;
pub const CAPTUREANDSENDPERFORMANCEANALYTICSEVENT: u16 = 537;
pub const CREATEDYNAMICMATERIALINSTANCE: u16 = 538;
pub const DEPROJECTMOUSEPOSITIONTOWORLD: u16 = 539;
pub const DESTROY_SHOW_CASE_HAND_CARD_UTILITY: u16 = 540;
pub const DISCONNECTSESSION: u16 = 541;
pub const DISPLAY_PLAYING_AGAINST_TEXT: u16 = 542;
pub const DO_ON_TURN_ENDED: u16 = 543;
pub const ENABLEINPUT: u16 = 544;
pub const END_MATCH_SAFETY: u16 = 545;
pub const EXPLOSION_PARTICLE_TEST: u16 = 546;
pub const FATALHEARTBEAT: u16 = 547;
pub const FINISHEDEVALUATINGACTIONSFORRECONNECT: u16 = 548;
pub const GET_ENEMY_PLAYER_NAME: u16 = 549;
pub const GET_FACTION_ICON_256_AIR: u16 = 550;
pub const GET_LANGUAGE_ENUM_FROM_CULTURE_STRING: u16 = 551;
pub const GET_SERVER_UTC: u16 = 552;
pub const GET_START_OF_TURN_SPAWN_CARDS: u16 = 553;
pub const GETACTIVESIDE: u16 = 554;
pub const GETACTORBOUNDS: u16 = 555;
pub const GETCLIENTSIDEHANDLOCATION: u16 = 556;
pub const GETENEMYPLAYERBOARDITEM: u16 = 557;
pub const GETFULLSCREENMODE: u16 = 558;
pub const GETMAINTEXTURE: u16 = 559;
pub const GETNEXTACTION: u16 = 560;
pub const GETONPLAYEDFROMHANDVISUALS: u16 = 561;
pub const GETOVERALLSCALABILITYLEVEL: u16 = 562;
pub const GETTIMELINELENGTH: u16 = 563;
pub const GETWIDGET: u16 = 564;
pub const INITIALIZE_MULTIPLAYER_VARIABLES: u16 = 565;
pub const ISHOVERED: u16 = 566;
pub const ISVALIDSOFTOBJECTREFERENCE: u16 = 567;
pub const K2_ADDACTORLOCALROTATION: u16 = 568;
pub const K2_ADDACTORWORLDOFFSET: u16 = 569;
pub const K2_ADDLOCALROTATION: u16 = 570;
pub const K2_DESTROYACTOR: u16 = 571;
pub const K2_DESTROYCOMPONENT: u16 = 572;
pub const K2_GETCOMPONENTTOWORLD: u16 = 573;
pub const K2_SETACTORLOCATION: u16 = 574;
pub const K2_SETACTORRELATIVELOCATION: u16 = 575;
pub const K2_SETACTORRELATIVETRANSFORM: u16 = 576;
pub const K2_SETACTORROTATION: u16 = 577;
pub const K2_SETACTORTRANSFORM: u16 = 578;
pub const K2_SETRELATIVELOCATION: u16 = 579;
pub const K2_SETRELATIVEROTATION: u16 = 580;
pub const K2_SETWORLDTRANSFORM: u16 = 581;
pub const LERP: u16 = 582;
pub const LOGPLAYEREVENT: u16 = 583;
pub const NOTEQUAL_ROTATORROTATOR: u16 = 584;
pub const NOTEQUAL_VECTOR2DVECTOR2D: u16 = 585;
pub const ON_CARD_HEALED: u16 = 586;
pub const ONCOVERTCARDPLAYEDFROMHAND: u16 = 587;
pub const ONCUSTOMFIELDSRECEIVECHANGES: u16 = 588;
pub const OPPONENTMULLIGANTIMEDOUT: u16 = 589;
pub const PLAYWORLDCAMERASHAKE: u16 = 590;
pub const RLERP: u16 = 591;
pub const RECEIVE_ACTION_DISCARD_MULTIPLE_CARDS: u16 = 592;
pub const RECEIVE_ACTION_XACTION_CARD_TO_DRAW_SELECTED: u16 = 593;
pub const RECONNECTDOMULLIGAN: u16 = 594;
pub const REMOVEFROMPARENT: u16 = 595;
pub const REQUESTRENDERUPDATE: u16 = 596;
pub const RESETVARIABLESFORRESYNC: u16 = 597;
pub const SAVEDECKCARDS: u16 = 598;
pub const SELECTTRANSFORM: u16 = 599;
pub const SEND_LOG_EVENT: u16 = 600;
pub const SENDCARDSTOMULLIGAN: u16 = 601;
pub const SET_CARD_HELP_TRANSFORM: u16 = 602;
pub const SET_CARDBACK_REFERENCES_TO_CONTROLLER_AND_LOAD: u16 = 603;
pub const SETACTORHIDDENINGAME: u16 = 604;
pub const SETACTORRELATIVESCALE3D: u16 = 605;
pub const SETACTORTICKENABLED: u16 = 606;
pub const SETALIGNMENTINVIEWPORT: u16 = 607;
pub const SETBOOLPARAMETER: u16 = 608;
pub const SETBRUSHFROMTEXTURE: u16 = 609;
pub const SETCOMPONENTTICKENABLED: u16 = 610;
pub const SETENCRYPTIONKEY_2: u16 = 611;
pub const SETFADEIN: u16 = 612;
pub const SETFADEOUT: u16 = 613;
pub const SETHORIZONTALALIGNMENT: u16 = 614;
pub const SETIMAGEDATATABLEROW: u16 = 615;
pub const SETISENABLED: u16 = 616;
pub const SETMAXDESIREDHEIGHT: u16 = 617;
pub const SETMOUSELOCATION: u16 = 618;
pub const SETNIAGARAVARIABLEVEC3: u16 = 619;
pub const SETPLAYRATE: u16 = 620;
pub const SETPOSITIONINVIEWPORT: u16 = 621;
pub const SETRELATIVESCALE3D: u16 = 622;
pub const SETRENDERSCALE: u16 = 623;
pub const SETRENDERTRANSFORMPIVOT: u16 = 624;
pub const SETSCALARPARAMETERVALUE: u16 = 625;
pub const SETSOUND: u16 = 626;
pub const SETSTRUCTUREPROPERTYBYNAME: u16 = 627;
pub const SETTEXTRENDERCOLOR: u16 = 628;
pub const SETUSERSPECIFIEDSCALE: u16 = 629;
pub const SETVERTICALALIGNMENT: u16 = 630;
pub const SETWAVEPARAMETER: u16 = 631;
pub const SET_ADDITEMS: u16 = 632;
pub const SPAWNDECALATLOCATION: u16 = 633;
pub const SPECTATEMATCH: u16 = 634;
pub const STARTEVALUATINGACTIONSFORRECONNECT: u16 = 635;
pub const TLERP: u16 = 636;
pub const TOGGLE_TEST_MODE: u16 = 637;
pub const UPDATE_CONTENTBYSELECTEDOFFER: u16 = 638;
pub const UPDATE_OPERABLE_COLOR: u16 = 639;
pub const UPDATEISBNPACKSPURCHASED: u16 = 640;
pub const GETBUFFSFROMCARDSASJSONSTRING: u16 = 641;
pub const ISAIMATCH: u16 = 642;
pub const RESETLASTPINGRECEIVEDTIME: u16 = 643;
pub const RESETLASTPINGSENTTIME: u16 = 644;
// A 档补遗：sweep 扫描出的 4 个 Python 参考确有实现的原生。
pub const CAN_BE_TARGETTED: u16 = 645;
pub const GET_IS_SERVER_CONFIG: u16 = 646;
pub const ON_AFTER_KREDIT_COST_CHANGED: u16 = 647;
pub const ON_AFTER_OPERATION_COST_CHANGED: u16 = 648;
pub const GET_LOGIC: u16 = 649;
pub const GET_CARD_FUNCTIONS: u16 = 650;
pub const GET_BOARD: u16 = 651;
pub const GET_ONLINE_MATCH: u16 = 652;
pub const GET_HAND_LOCATION_BY_SIDE: u16 = 653;
pub const ARRAY_RANDOM_FROM_STREAM: u16 = 654;
pub const BAKER_STREET_CANDIDATES: u16 = 655;




pub const ALL: &[(&str, u16)] = &[
    ("Add_IntInt", ADD_INT_INT),
    ("Less_IntInt", LESS_INT_INT),
    ("EqualEqual_NameName", EQUAL_EQUAL_NAME_NAME),
    ("Greater_IntInt", GREATER_INT_INT),
    ("EqualEqual_ByteByte", EQUAL_EQUAL_BYTE_BYTE),
    ("IsValid", IS_VALID),
    ("GetOppositeSide", GET_OPPOSITE_SIDE),
    ("EqualEqual_IntInt", EQUAL_EQUAL_INT_INT),
    ("Not_PreBool", NOT_PRE_BOOL),
    ("BooleanAND", BOOLEAN_AND),
    ("BooleanOR", BOOLEAN_OR),
    ("LessEqual_IntInt", LESS_EQUAL_INT_INT),
    ("GreaterEqual_IntInt", GREATER_EQUAL_INT_INT),
    ("NotEqual_IntInt", NOT_EQUAL_INT_INT),
    ("Array_Get", ARRAY_GET),
    ("Array_Length", ARRAY_LENGTH),
    ("Array_IsEmpty", ARRAY_IS_EMPTY),
    ("Array_Add", ARRAY_ADD),
    ("IsUnit", IS_UNIT),
    ("IsOrder", IS_ORDER),
    ("IsLocation", IS_LOCATION),
    ("IsGotcha", IS_GOTCHA),
    ("IsLocatedOnBoard", IS_LOCATED_ON_BOARD),
    ("IsWeatherCard", IS_WEATHER_CARD),
    ("NotEqual_ByteByte", NOT_EQUAL_BYTE_BYTE),
    ("IsAirUnit", IS_AIR_UNIT),
    ("IsSameSideUnit", IS_SAME_SIDE_UNIT),
    ("IsSideActive", IS_SIDE_ACTIVE),
    ("GetTurnNumber", GET_TURN_NUMBER),
    ("Subtract_IntInt", SUBTRACT_INT_INT),
    ("Array_IsNotEmpty", ARRAY_IS_NOT_EMPTY),
    ("Array_Clear", ARRAY_CLEAR),
    ("IsInfantry", IS_INFANTRY),
    ("IsTank", IS_TANK),
    ("IsGroundUnit", IS_GROUND_UNIT),
    ("IsLocatedInDeck", IS_LOCATED_IN_DECK),
    ("IsLocatedInHand", IS_LOCATED_IN_HAND),
    ("IsLocatedInDiscard", IS_LOCATED_IN_DISCARD),
    ("WhichChooseOne", WHICH_CHOOSE_ONE),
    ("getKreditBySide", GET_KREDIT_BY_SIDE),
    ("setKreditBySide", SET_KREDIT_BY_SIDE),
    ("getKreditSlotBySide", GET_KREDIT_SLOT_BY_SIDE),
    ("setKreditSlotBySide", SET_KREDIT_SLOT_BY_SIDE),
    ("getMaxPossibleKredits", GET_MAX_POSSIBLE_KREDITS),
    ("GetHqDefense", GET_HQ_DEFENSE),
    ("DamageHQ", DAMAGE_HQ),
    ("GetDefense", GET_DEFENSE),
    ("SetDefense", SET_DEFENSE),
    ("GetAttack", GET_ATTACK),
    ("SetAttack", SET_ATTACK),
    ("GetMaxDefense", GET_MAX_DEFENSE),
    ("SetMaxDefense", SET_MAX_DEFENSE),
    ("GetRange", GET_RANGE),
    ("SetRange", SET_RANGE),
    ("GetCardsOnBoardBySide", GET_CARDS_ON_BOARD_BY_SIDE),
    ("GetCardsInHandBySide", GET_CARDS_IN_HAND_BY_SIDE),
    ("GetDeckByside", GET_DECK_BY_SIDE),
    ("DrawCardsFromDeckBySide", DRAW_CARDS_FROM_DECK_BY_SIDE),
    ("IsDamaged", IS_DAMAGED),
    ("CampaignAddAttack", CAMPAIGN_ADD_ATTACK),
    ("CampaignAddDefense", CAMPAIGN_ADD_DEFENSE),
    ("CampaignAddAmbush", CAMPAIGN_ADD_AMBUSH),
    ("CampaignAddBlitz", CAMPAIGN_ADD_BLITZ),
    ("CampaignAddFury", CAMPAIGN_ADD_FURY),
    ("CampaignAddGuard", CAMPAIGN_ADD_GUARD),
    ("CampaignAddMobilize", CAMPAIGN_ADD_MOBILIZE),
    ("CampaignAddSmokescreen", CAMPAIGN_ADD_SMOKESCREEN),
    ("CampaignRemoveMobilize", CAMPAIGN_REMOVE_MOBILIZE),
    ("CampaignRemoveSmokescreen", CAMPAIGN_REMOVE_SMOKESCREEN),
    ("CampaignIncreaseHeavyArmor", CAMPAIGN_INCREASE_HEAVY_ARMOR),
    ("CampaignSetOpCost", CAMPAIGN_SET_OP_COST),
    ("CampaignAddOpCost", CAMPAIGN_ADD_OP_COST),
    ("CustomName1HasAttribute", CUSTOM_NAME1_HAS_ATTRIBUTE),
    ("GetCustomName2Attributes", GET_CUSTOM_NAME2_ATTRIBUTES),
    ("GetSupportLineBySide", GET_SUPPORT_LINE_BY_SIDE),
    ("GetDeckSizeBySide", GET_DECK_SIZE_BY_SIDE),
    ("GetHandSizeBySide", GET_HAND_SIZE_BY_SIDE),
    ("getTotalDefense", GET_TOTAL_DEFENSE),
    ("getAttackTempBuffAmount", GET_ATTACK_TEMP_BUFF_AMOUNT),
    ("isBuffedByCard", IS_BUFFED_BY_CARD),
    ("MakeCardVeteran", MAKE_CARD_VETERAN),
    ("GetEmptyText", GET_EMPTY_TEXT),
    ("GetGameState", GET_GAME_STATE),
    ("GetGameMode", GET_GAME_MODE),
    ("ReportError", REPORT_ERROR),
    ("GetStaticText", GET_STATIC_TEXT),
    ("CampaignAddKreditCost", CAMPAIGN_ADD_KREDIT_COST),
    ("getTotalOperationCost", GET_TOTAL_OPERATION_COST),
    ("CanMoveAndAttackInTheSameTurn", CAN_MOVE_AND_ATTACK_IN_THE_SAME_TURN),
    ("JsonMakeInt", JSON_MAKE_INT),
    ("JsonMakeString", JSON_MAKE_STRING),
    ("JsonMakeBool", JSON_MAKE_BOOL),
    ("JsonMakeFloat", JSON_MAKE_FLOAT),
    ("JsonMakeArray", JSON_MAKE_ARRAY),
    ("JsonMakeField", JSON_MAKE_FIELD),
    ("JsonHasField", JSON_HAS_FIELD),
    ("JsonHasTypedField", JSON_HAS_TYPED_FIELD),
    ("JsonRemoveField", JSON_REMOVE_FIELD),
    ("Conv_JsonObjectToJsonValue", CONV_JSON_OBJECT_TO_JSON_VALUE),
    ("Conv_JsonValueToArray", CONV_JSON_VALUE_TO_ARRAY),
    // T1: generic Kismet math / string / conversion / container library (see the constants above)
    ("NotEqual_StriStri", NOT_EQUAL_STRI_STRI),
    ("Conv_IntToString", CONV_INT_TO_STRING),
    ("Conv_IntToBool", CONV_INT_TO_BOOL),
    ("Conv_NameToString", CONV_NAME_TO_STRING),
    ("Array_Contains", ARRAY_CONTAINS),
    ("GetEnumeratorUserFriendlyName", GET_ENUMERATOR_USER_FRIENDLY_NAME),
    ("EqualEqual_StrStr", EQUAL_EQUAL_STR_STR),
    ("Multiply_IntInt", MULTIPLY_INT_INT),
    ("Array_LastIndex", ARRAY_LAST_INDEX),
    ("PrintString", PRINT_STRING),
    ("Clamp", CLAMP),
    ("Max", MAX),
    ("Min", MIN),
    ("Conv_JsonValueToInteger", CONV_JSON_VALUE_TO_INTEGER),
    ("Len", LEN),
    ("Conv_JsonValueToBool", CONV_JSON_VALUE_TO_BOOL),
    ("GetTheOtherSide", GET_THE_OTHER_SIDE),
    ("Array_Remove", ARRAY_REMOVE),
    ("Array_AddUnique", ARRAY_ADD_UNIQUE),
    ("Conv_JsonValueToString", CONV_JSON_VALUE_TO_STRING),
    ("SelectInt", SELECT_INT),
    ("TextIsEmpty", TEXT_IS_EMPTY),
    ("Conv_ByteToInt", CONV_BYTE_TO_INT),
    ("Array_IsValidIndex", ARRAY_IS_VALID_INDEX),
    ("NotEqual_NameName", NOT_EQUAL_NAME_NAME),
    ("Conv_TextToString", CONV_TEXT_TO_STRING),
    ("Conv_StringToName", CONV_STRING_TO_NAME),
    ("Divide_IntInt", DIVIDE_INT_INT),
    ("EnumCompareSide", ENUM_COMPARE_SIDE),
    ("EnumCompareCardLocation", ENUM_COMPARE_CARD_LOCATION),
    ("EnumCompareFaction", ENUM_COMPARE_FACTION),
    ("IsEmpty", IS_EMPTY),
    ("Abs_Int", ABS_INT),
    ("BooleanNOR", BOOLEAN_NOR),
    ("EqualEqual_BoolBool", EQUAL_EQUAL_BOOL_BOOL),
    ("EqualEqual_StriStri", EQUAL_EQUAL_STRI_STRI),
    ("Concat_StrStr", CONCAT_STR_STR),
    ("Conv_IntToText", CONV_INT_TO_TEXT),
    ("IsGameplayTagValid", IS_GAMEPLAY_TAG_VALID),
    ("Array_Find", ARRAY_FIND),
    ("Array_RemoveItem", ARRAY_REMOVE_ITEM),
    ("Array_Append", ARRAY_APPEND),
    ("Array_Insert", ARRAY_INSERT),
    ("MakeLiteralInt", MAKE_LITERAL_INT),
    ("MakeLiteralByte", MAKE_LITERAL_BYTE),
    ("MakeLiteralText", MAKE_LITERAL_TEXT),
    ("Conv_IntToDouble", CONV_INT_TO_DOUBLE),
    ("Conv_IntToInt64", CONV_INT_TO_INT64),
    ("SelectString", SELECT_STRING),
    ("EqualEqual_DoubleDouble", EQUAL_EQUAL_DOUBLE_DOUBLE),
    ("Array_Set", ARRAY_SET),
    ("Array_Reverse", ARRAY_REVERSE),
    ("Array_Identical", ARRAY_IDENTICAL),
    ("Array_Resize", ARRAY_RESIZE),
    ("Percent_IntInt", PERCENT_INT_INT),
    ("Conv_StringToInt", CONV_STRING_TO_INT),
    ("getTotalAttack", GET_TOTAL_ATTACK),
    ("Conv_BoolToInt", CONV_BOOL_TO_INT),
    ("Conv_IntToByte", CONV_INT_TO_BYTE),
    ("Conv_Int64ToInt", CONV_INT64_TO_INT),
    ("Conv_StringToText", CONV_STRING_TO_TEXT),
    ("NotEqual_StrStr", NOT_EQUAL_STR_STR),
    ("EqualEqual_TextText", EQUAL_EQUAL_TEXT_TEXT),
    ("StringIsEmpty", STRING_IS_EMPTY),
    ("ToLower", TO_LOWER),
    ("FMod", F_MOD),
    ("FTrunc", F_TRUNC),
    ("LeftChop", LEFT_CHOP),
    ("RightChop", RIGHT_CHOP),
    ("Conv_DoubleToString", CONV_DOUBLE_TO_STRING),
    ("Map_Find", MAP_FIND),
    ("Map_Clear", MAP_CLEAR),
    ("Map_Add", MAP_ADD),
    ("Map_Keys", MAP_KEYS),
    ("Map_Values", MAP_VALUES),
    ("Map_IsNotEmpty", MAP_IS_NOT_EMPTY),
    ("Map_Contains", MAP_CONTAINS),
    ("Map_Length", MAP_LENGTH),
    ("Map_IsEmpty", MAP_IS_EMPTY),
    ("Map_Remove", MAP_REMOVE),
    ("Set_Contains", SET_CONTAINS),
    ("Set_Clear", SET_CLEAR),
    ("Set_ToArray", SET_TO_ARRAY),
    ("Set_Add", SET_ADD),
    ("Set_Remove", SET_REMOVE),
    ("Set_Length", SET_LENGTH),
    ("Set_IsNotEmpty", SET_IS_NOT_EMPTY),
    ("DirectClientLogger", DIRECT_CLIENT_LOGGER),
    ("IsUnrevealedCovertCard", IS_UNREVEALED_COVERT_CARD),
    ("HasCustomAbility", HAS_CUSTOM_ABILITY),
    ("IsVeteran", IS_VETERAN),
    ("HasCustomAbilityFromCard", HAS_CUSTOM_ABILITY_FROM_CARD),
    ("getHasGameplayTag", GET_HAS_GAMEPLAY_TAG),
    ("getHasFury", GET_HAS_FURY),
    ("getHasGuard", GET_HAS_GUARD),
    ("getHasBlitz", GET_HAS_BLITZ),
    ("getHasSmokescreen", GET_HAS_SMOKESCREEN),
    ("getHasAmbush", GET_HAS_AMBUSH),
    ("getHasShock", GET_HAS_SHOCK),
    ("getHasImmune", GET_HAS_IMMUNE),
    ("hasActivePincerEffect", HAS_ACTIVE_PINCER_EFFECT),
    ("getHasMobilize", GET_HAS_MOBILIZE),
    ("HasBond", HAS_BOND),
    ("getHasAlpine", GET_HAS_ALPINE),
    ("IsExile", IS_EXILE),
    ("HasCantAttack", HAS_CANT_ATTACK),
    ("HasCantAttackType", HAS_CANT_ATTACK_TYPE),
    ("HasCantBeAttackedBy", HAS_CANT_BE_ATTACKED_BY),
    ("getAndDecryptKredit", GET_AND_DECRYPT_KREDIT),
    ("getTotalKreditCost", GET_TOTAL_KREDIT_COST),
    ("getAndDecryptAttack", GET_AND_DECRYPT_ATTACK),
    ("IsForecastCard", IS_FORECAST_CARD),
    ("setAndEncryptDefense", SET_AND_ENCRYPT_DEFENSE),
    ("getAndDecryptDefense", GET_AND_DECRYPT_DEFENSE),
    ("setAndEncryptKredit", SET_AND_ENCRYPT_KREDIT),
    ("getTotalHeavyArmor", GET_TOTAL_HEAVY_ARMOR),
    ("CustomName1Add", CUSTOM_NAME1_ADD),
    ("CustomName1Remove", CUSTOM_NAME1_REMOVE),
    ("CustomName2Add", CUSTOM_NAME2_ADD),
    ("CustomName2Remove", CUSTOM_NAME2_REMOVE),
    ("IsReconnectMatch", IS_RECONNECT_MATCH),
    ("EqualEqual_ObjectObject", EQUAL_EQUAL_OBJECT_OBJECT),
    ("NotEqual_ObjectObject", NOT_EQUAL_OBJECT_OBJECT),
    ("Format", FORMAT),
    ("ParseIntoArray", PARSE_INTO_ARRAY),
    ("SetStaticCampaignName", SET_STATIC_CAMPAIGN_NAME),
    ("GetStaticCampaignName", GET_STATIC_CAMPAIGN_NAME),
    ("InitializeEncryption", INITIALIZE_ENCRYPTION),
    ("GetEncryptionKey", GET_ENCRYPTION_KEY),
    ("InitStaticGameplayTags", INIT_STATIC_GAMEPLAY_TAGS),
    ("SetObjectiveCounter", SET_OBJECTIVE_COUNTER),
    ("NotiferStarCounterChanged", NOTIFER_STAR_COUNTER_CHANGED),
    ("OnCreateCard", ON_CREATE_CARD),
    ("CopyData", COPY_DATA),
    ("IsEditor", IS_EDITOR),
    ("IsOwnedByClientSide", IS_OWNED_BY_CLIENT_SIDE),
    ("IsArtillery", IS_ARTILLERY),
    ("NotEqual_BoolBool", NOT_EQUAL_BOOL_BOOL),
    ("setAndEncryptAttack", SET_AND_ENCRYPT_ATTACK),
    ("setAndEncryptAttackBuff", SET_AND_ENCRYPT_ATTACK_BUFF),
    ("getAndDecryptAttackBuff", GET_AND_DECRYPT_ATTACK_BUFF),
    ("CustomName2HasAttribute", CUSTOM_NAME2_HAS_ATTRIBUTE),
    ("GetTagName", GET_TAG_NAME),
    ("JsonMake", JSON_MAKE),
    ("GetOrSpawnActor", GET_OR_SPAWN_ACTOR),
    ("MakeRandomStream", MAKE_RANDOM_STREAM),
    ("RandomIntegerInRangeFromStream", RANDOM_INTEGER_IN_RANGE_FROM_STREAM),
    ("Array_ShuffleFromStream", ARRAY_SHUFFLE_FROM_STREAM),
    ("getAndDecryptKreditBuff", GET_AND_DECRYPT_KREDIT_BUFF),
    ("getKreditTempBuffAmount", GET_KREDIT_TEMP_BUFF_AMOUNT),
    ("HasIntel", HAS_INTEL),
    ("getIntel", GET_INTEL),
    ("HasAttackLeft", HAS_ATTACK_LEFT),
    ("IsPinned", IS_PINNED),
    ("ShouldGotchaTrigger", SHOULD_GOTCHA_TRIGGER),
    ("getCardsBuffedByThisCard", GET_CARDS_BUFFED_BY_THIS_CARD),
    ("IsBomber", IS_BOMBER),
    ("GetFrameCount", GET_FRAME_COUNT),
    ("GetObjectClass", GET_OBJECT_CLASS),
    ("MatchesTag", MATCHES_TAG),
    ("Conv_JsonValueToObject", CONV_JSON_VALUE_TO_OBJECT),
    ("Conv_JsonObjectToString", CONV_JSON_OBJECT_TO_STRING),
    ("GetAllActorsOfClass", GET_ALL_ACTORS_OF_CLASS),
    ("GetAllWidgetsOfClass", GET_ALL_WIDGETS_OF_CLASS),
    ("GetActorOfClass", GET_ACTOR_OF_CLASS),
    ("GetPlayerController", GET_PLAYER_CONTROLLER),
    ("GetEngineSubsystem", GET_ENGINE_SUBSYSTEM),
    ("LoadGameFromSlot", LOAD_GAME_FROM_SLOT),
    ("CreateSaveGameObject", CREATE_SAVE_GAME_OBJECT),
    ("GetGameInstance", GET_GAME_INSTANCE),
    ("GetGameInstanceSubsystem", GET_GAME_INSTANCE_SUBSYSTEM),
    ("IsAntiAir", IS_ANTI_AIR),
    ("setAndEncryptKreditBuff", SET_AND_ENCRYPT_KREDIT_BUFF),
    ("IsValidClass", IS_VALID_CLASS),
    ("RemoveGameplayTag", REMOVE_GAMEPLAY_TAG),
    ("GetEnumeratorValueFromIndex", GET_ENUMERATOR_VALUE_FROM_INDEX),
    ("Split", SPLIT),
    ("GetValidValue", GET_VALID_VALUE),
    ("IsFighter", IS_FIGHTER),
    ("BranchOnProviderWithEditorTestSupport", BRANCH_ON_PROVIDER_WITH_EDITOR_TEST_SUPPORT),
    ("SaveGameToSlot", SAVE_GAME_TO_SLOT),
    ("MakeTransform", MAKE_TRANSFORM),
    ("BranchOnConfiguration", BRANCH_ON_CONFIGURATION),
    ("GetString", GET_STRING),
    ("LogError", LOG_ERROR),
    ("StartsWith", STARTS_WITH),
    ("GetStaticType", GET_STATIC_TYPE),
    ("GetStaticKredits", GET_STATIC_KREDITS),
    ("Divide_DoubleDouble", DIVIDE_DOUBLE_DOUBLE),
    ("GetInt", GET_INT),
    ("GetBool", GET_BOOL),
    ("StackTrace", STACK_TRACE),
    ("PrintText", PRINT_TEXT),
    ("Replace", REPLACE),
    ("GetTimeSeconds", GET_TIME_SECONDS),
    ("GetRealTimeSeconds", GET_REAL_TIME_SECONDS),
    ("Multiply_DoubleDouble", MULTIPLY_DOUBLE_DOUBLE),
    ("EndsWith", ENDS_WITH),
    ("Conv_StringToJsonObject", CONV_STRING_TO_JSON_OBJECT),
    ("GetCombatKeywords", GET_COMBAT_KEYWORDS),
    ("BeginDeferredActorSpawnFromClass", BEGIN_DEFERRED_ACTOR_SPAWN_FROM_CLASS),
    ("DateTimeFromString", DATE_TIME_FROM_STRING),
    ("TryGetDeckCodeFromCardType", TRY_GET_DECK_CODE_FROM_CARD_TYPE),
    ("StringExplode", STRING_EXPLODE),
    ("Greater_DateTimeDateTime", GREATER_DATE_TIME_DATE_TIME),
    ("Create", CREATE),
    ("K2_ClearAndInvalidateTimerHandle", K2_CLEAR_AND_INVALIDATE_TIMER_HANDLE),
    ("GetDataTableRowNames", GET_DATA_TABLE_ROW_NAMES),
    ("BranchOnPlatformType", BRANCH_ON_PLATFORM_TYPE),
    ("isConsole", IS_CONSOLE),
    ("HasRole", HAS_ROLE),
    ("GetStaticFaction", GET_STATIC_FACTION),
    ("AddChildToVerticalBox", ADD_CHILD_TO_VERTICAL_BOX),
    ("Add_VectorVector", ADD_VECTOR_VECTOR),
    ("Subtract_DoubleDouble", SUBTRACT_DOUBLE_DOUBLE),
    ("RandomFloatInRange", RANDOM_FLOAT_IN_RANGE),
    ("HasMovementLeft", HAS_MOVEMENT_LEFT),
    ("IsInputKeyDown", IS_INPUT_KEY_DOWN),
    ("GetStaticCard", GET_STATIC_CARD),
    ("IsChooseOneCard", IS_CHOOSE_ONE_CARD),
    ("SpawnObject", SPAWN_OBJECT),
    ("getHasVeteranUpgrade", GET_HAS_VETERAN_UPGRADE),
    ("ResetCardAttributes", RESET_CARD_ATTRIBUTES),
    ("GetFactionEnum", GET_FACTION_ENUM),
    ("Set_RemoveItems", SET_REMOVE_ITEMS),
    ("GetDataTableRowFromName", GET_DATA_TABLE_ROW_FROM_NAME),
    ("getStaticVeteranUpgrade", GET_STATIC_VETERAN_UPGRADE),
    ("Multiply_IntFloat", MULTIPLY_INT_FLOAT),
    ("FinishSpawningActor", FINISH_SPAWNING_ACTOR),
    ("GetViewportSize", GET_VIEWPORT_SIZE),
    ("Less_DateTimeDateTime", LESS_DATE_TIME_DATE_TIME),
    ("TryGetCardTypeFromDeckCode", TRY_GET_CARD_TYPE_FROM_DECK_CODE),
    ("SetPlayingSide", SET_PLAYING_SIDE),
    ("GetClientSideInfo", GET_CLIENT_SIDE_INFO),
    ("IsClientPlaying", IS_CLIENT_PLAYING),
    ("BreakVector2D", BREAKVECTOR2D),
    ("Add_DoubleDouble", ADD_DOUBLEDOUBLE),
    ("GetCurrentCulture", GETCURRENTCULTURE),
    ("MultiplyMultiply_FloatFloat", MULTIPLYMULTIPLY_FLOATFLOAT),
    ("Greater_DoubleDouble", GREATER_DOUBLEDOUBLE),
    ("isMobile", ISMOBILE),
    ("SetNamePropertyByName", SETNAMEPROPERTYBYNAME),
    ("MakeVector", MAKEVECTOR),
    ("BreakVector", BREAKVECTOR),
    ("K2_GetComponentLocation", K2_GETCOMPONENTLOCATION),
    ("GetTransform", GETTRANSFORM),
    ("K2_GetActorLocation", K2_GETACTORLOCATION),
    ("CreateCopy", CREATECOPY),
    ("Delay", DELAY),
    ("SetupSidesInBattle", SETUPSIDESINBATTLE),
    ("SetSession", SETSESSION),
    ("GetJSONArray", GETJSONARRAY),
    ("GetCardbackAsset", GETCARDBACKASSET),
    ("GetInputTouchState", GETINPUTTOUCHSTATE),
    ("CardEffectToEffectBar", CARDEFFECTTOEFFECTBAR),
    ("GetCurrentActionID", GETCURRENTACTIONID),
    ("AddActionWithSub", ADDACTIONWITHSUB),
    ("FMin", FMIN),
    ("JoinStringArray", JOINSTRINGARRAY),
    ("SetIsReconecting", SETISRECONECTING),
    ("IsChecked", ISCHECKED),
    ("GetUserWidgetObject", GETUSERWIDGETOBJECT),
    ("FCeil", FCEIL),
    ("Right", RIGHT),
    ("Contains", CONTAINS),
    ("Conv_BoolToString", CONV_BOOLTOSTRING),
    ("ApplyGameplayEffect", APPLYGAMEPLAYEFFECT),
    ("SetExtraPlayTriggers", SETEXTRAPLAYTRIGGERS),
    ("GetStaticCardSet", GETSTATICCARDSET),
    ("DoesEffectTagExist", DOESEFFECTTAGEXIST),
    ("MinOfIntArray", MINOFINTARRAY),
    ("MakeGameplayTagContainerFromArray", MAKEGAMEPLAYTAGCONTAINERFROMARRAY),
    ("UpdateExtraPlayTriggers", UPDATEEXTRAPLAYTRIGGERS),
    ("RemoveGameplayEffectByInstigator", REMOVEGAMEPLAYEFFECTBYINSTIGATOR),
    ("InitializeGameState", INITIALIZEGAMESTATE),
    ("SetBoolPropertyByName", SETBOOLPROPERTYBYNAME),
    ("GetAllChildrenGameplayTagsAsStrings", GETALLCHILDRENGAMEPLAYTAGSASSTRINGS),
    ("SetVisibility", SETVISIBILITY),
    ("IsInViewport", ISINVIEWPORT),
    ("GetGameUserSettings", GETGAMEUSERSETTINGS),
    ("PlayAnimation", PLAYANIMATION),
    ("ResetMatchVariable", RESETMATCHVARIABLE),
    ("IsVisible", ISVISIBLE),
    ("AddToViewport", ADDTOVIEWPORT),
    ("Conv_BoolToByte", CONV_BOOLTOBYTE),
    ("GetHUD", GETHUD),
    ("GetAttachedActors", GETATTACHEDACTORS),
    ("ReplaceInline", REPLACEINLINE),
    ("GetPlayerLibrary", GETPLAYERLIBRARY),
    ("FromSeconds", FROMSECONDS),
    ("GetPrimaryAssetIdList", GETPRIMARYASSETIDLIST),
    ("IsSimulatingInEditor", ISSIMULATINGINEDITOR),
    ("MakeBrushFromMaterial", MAKEBRUSHFROMMATERIAL),
    ("MakeBrushFromTexture", MAKEBRUSHFROMTEXTURE),
    ("GetCurrentLevelName", GETCURRENTLEVELNAME),
    ("ActorHasTag", ACTORHASTAG),
    ("GetProjectVersion", GETPROJECTVERSION),
    ("GreaterEqual_DateTimeDateTime", GREATEREQUAL_DATETIMEDATETIME),
    ("LessEqual_DateTimeDateTime", LESSEQUAL_DATETIMEDATETIME),
    ("MakeDateTime", MAKEDATETIME),
    ("GetAbsoluteSize", GETABSOLUTESIZE),
    ("LoadLanguageSettings", LOADLANGUAGESETTINGS),
    ("DoesSaveGameExist", DOESSAVEGAMEEXIST),
    ("SetDoublePropertyByName", SETDOUBLEPROPERTYBYNAME),
    ("GetSubstring", GETSUBSTRING),
    ("IsValidInterface", ISVALIDINTERFACE),
    ("hasActiveCountdownEffect", HASACTIVECOUNTDOWNEFFECT),
    ("GetRelativeTransform", GETRELATIVETRANSFORM),
    ("SetStringPropertyByName", SETSTRINGPROPERTYBYNAME),
    ("DeprojectScreenToWorld", DEPROJECTSCREENTOWORLD),
    ("MakeRotator", MAKEROTATOR),
    ("GetOnAttackVisuals", GETONATTACKVISUALS),
    ("LoadOtherSettings", LOADOTHERSETTINGS),
    ("SetHiddenInGame", SETHIDDENINGAME),
    ("FClamp", FCLAMP),
    ("GetOtherSideInfo", GETOTHERSIDEINFO),
    ("SelectFloat", SELECTFLOAT),
    ("IsConnected", ISCONNECTED),
    ("isDraftMatch", ISDRAFTMATCH),
    ("GetOpponentSideHandLocation", GETOPPONENTSIDEHANDLOCATION),
    ("SelectVector", SELECTVECTOR),
    ("MakeLiteralString", MAKELITERALSTRING),
    ("IsPlaying", ISPLAYING),
    ("BreakTransform", BREAKTRANSFORM),
    ("PlayFromStart", PLAYFROMSTART),
    ("ProjectWorldToScreen", PROJECTWORLDTOSCREEN),
    ("GetAttachParent", GETATTACHPARENT),
    ("NotEqualExactly_Vector2DVector2D", NOTEQUALEXACTLY_VECTOR2DVECTOR2D),
    ("ProjectWorldLocationToScreen", PROJECTWORLDLOCATIONTOSCREEN),
    ("GetStaticAttack", GETSTATICATTACK),
    ("SetObjectPropertyByName", SETOBJECTPROPERTYBYNAME),
    ("EqualEqual_ClassClass", EQUALEQUAL_CLASSCLASS),
    ("SetTextPropertyByName", SETTEXTPROPERTYBYNAME),
    ("AddCard", ADDCARD),
    ("GetDeckCode", GETDECKCODE),
    ("getStringFromClipboard", GETSTRINGFROMCLIPBOARD),
    ("BreakDateTime", BREAKDATETIME),
    ("ConvertCardSetEnumToSnakeCase", CONVERTCARDSETENUMTOSNAKECASE),
    ("ChangeCardback", CHANGECARDBACK),
    ("GetPlatformName", GETPLATFORMNAME),
    ("Conv_BoolToText", CONV_BOOLTOTEXT),
    ("GetPackAmountsInOffer", GETPACKAMOUNTSINOFFER),
    ("GetStaticExileFaction", GETSTATICEXILEFACTION),
    ("EnumCompareType", ENUMCOMPARETYPE),
    ("GetPlayingSide", GET_PLAYING_SIDE),
    ("GetClientSide", GET_CLIENT_SIDE),
    ("GetOpponentSide", GET_OPPONENT_SIDE),
    ("Less_DoubleDouble", LESS_DOUBLEDOUBLE),
    ("GreaterEqual_DoubleDouble", GREATEREQUAL_DOUBLEDOUBLE),
    ("Subtract_VectorVector", SUBTRACT_VECTORVECTOR),
    ("OpponentEndedTurnViaTimeout", OPPONENTENDEDTURNVIATIMEOUT),
    ("NewTurn", NEWTURN),
    ("K2_SetTimerDelegate", K2_SETTIMERDELEGATE),
    ("MakeVector2D", MAKEVECTOR2D),
    ("Conv_DoubleToVector", CONV_DOUBLETOVECTOR),
    ("SetIntPropertyByName", SETINTPROPERTYBYNAME),
    ("Pause", PAUSE),
    ("NotEqual_TextText", NOTEQUAL_TEXTTEXT),
    ("ResetCounters", RESETCOUNTERS),
    ("HasAnyTags", HASANYTAGS),
    ("Add_DateTimeTimespan", ADD_DATETIMETIMESPAN),
    ("GetObjectFromPrimaryAssetId", GETOBJECTFROMPRIMARYASSETID),
    ("Left", LEFT),
    ("Conv_ObjectToSoftObjectReference", CONV_OBJECTTOSOFTOBJECTREFERENCE),
    ("UtcNow", UTCNOW),
    ("SpawnActorIntoLevel", SPAWNACTORINTOLEVEL),
    ("NotEqual_DateTimeDateTime", NOTEQUAL_DATETIMEDATETIME),
    ("GetCultureStringForLanguage", GETCULTURESTRINGFORLANGUAGE),
    ("LocalToViewport", LOCALTOVIEWPORT),
    ("IsNumeric", ISNUMERIC),
    ("setEncryptionKey", SETENCRYPTIONKEY),
    ("Round", ROUND),
    ("SortCardsByName", SORTCARDSBYNAME),
    ("GetAllActorsWithTag", GETALLACTORSWITHTAG),
    ("Less_ByteByte", LESS_BYTEBYTE),
    ("MapRangeClamped", MAPRANGECLAMPED),
    ("FilterUGCText", FILTERUGCTEXT),
    ("Multiply_VectorFloat", MULTIPLY_VECTORFLOAT),
    ("NearlyEqual_FloatFloat", NEARLYEQUAL_FLOATFLOAT),
    ("ComposeRotators", COMPOSEROTATORS),
    ("Abs", ABS),
    ("SelectRotator", SELECTROTATOR),
    ("SpawnSystemAtLocation", SPAWNSYSTEMATLOCATION),
    ("Divide_Vector2DVector2D", DIVIDE_VECTOR2DVECTOR2D),
    ("GetDisplayName", GETDISPLAYNAME),
    ("GetStaticDefense", GETSTATICDEFENSE),
    ("Conv_SoftObjectReferenceToObject", CONV_SOFTOBJECTREFERENCETOOBJECT),
    ("MakeLiteralName", MAKELITERALNAME),
    ("EndTurn", ENDTURN),
    ("OpenLevel", OPENLEVEL),
    ("PlaySoundAtLocation", PLAYSOUNDATLOCATION),
    ("LineTraceMultiForObjects", LINETRACEMULTIFOROBJECTS),
    ("GetServerTime", GETSERVERTIME),
    ("Subtract_Vector2DVector2D", SUBTRACT_VECTOR2DVECTOR2D),
    ("SpawnSoundAtLocation", SPAWNSOUNDATLOCATION),
    ("Conv_VectorToString", CONV_VECTORTOSTRING),
    ("SetBytePropertyByName", SETBYTEPROPERTYBYNAME),
    ("Add_Vector2DVector2D", ADD_VECTOR2DVECTOR2D),
    ("GreaterGreater_VectorRotator", GREATERGREATER_VECTORROTATOR),
    ("VSize2D", VSIZE2D),
    ("NearlyEqual_TransformTransform", NEARLYEQUAL_TRANSFORMTRANSFORM),
    ("SpawnEmitterAtLocation", SPAWNEMITTERATLOCATION),
    ("ClassIsChildOf", CLASSISCHILDOF),
    ("Conv_Vector2dToString", CONV_VECTOR2DTOSTRING),
    ("Multiply_VectorVector", MULTIPLY_VECTORVECTOR),
    ("BreakHitResult", BREAKHITRESULT),
    ("HasMatchStarted", HASMATCHSTARTED),
    ("GetKardsAssetManager", GETKARDSASSETMANAGER),
    ("LessEqual_DoubleDouble", LESSEQUAL_DOUBLEDOUBLE),
    ("FMax", FMAX),
    ("K2_SetActorRelativeRotation", K2_SETACTORRELATIVEROTATION),
    ("GetObjectName", GETOBJECTNAME),
    ("GetKardMap", GETKARDMAP),
    ("LoadAsset", LOADASSET),
    ("VLerp", VLERP),
    ("FindSubstring", FINDSUBSTRING),
    ("Conv_SoftClassReferenceToClass", CONV_SOFTCLASSREFERENCETOCLASS),
    ("GetOrCreateWidget", GETORCREATEWIDGET),
    ("GetActorScale3D", GETACTORSCALE3D),
    ("MakeTimespan", MAKETIMESPAN),
    ("toggleTurnTimer", TOGGLETURNTIMER),
    ("RandomFloat", RANDOMFLOAT),
    ("RetriggerableDelay", RETRIGGERABLEDELAY),
    ("SetActorScale3D", SETACTORSCALE3D),
    ("NotEqual_VectorVector", NOTEQUAL_VECTORVECTOR),
    ("Activate", ACTIVATE),
    ("Add Sub Action Discard Card", ADD_SUB_ACTION_DISCARD_CARD),
    ("Add Sub Action Move Card to New Location", ADD_SUB_ACTION_MOVE_CARD_TO_NEW_LOCATION),
    ("AddActionWithSubAndState", ADDACTIONWITHSUBANDSTATE),
    ("AddChildToHorizontalBox", ADDCHILDTOHORIZONTALBOX),
    ("AddComponent", ADDCOMPONENT),
    ("AddStaticCard", ADDSTATICCARD),
    ("Add_VectorFloat", ADD_VECTORFLOAT),
    ("Array_Random", ARRAY_RANDOM),
    ("Battle Aspect Size Factor", BATTLE_ASPECT_SIZE_FACTOR),
    ("BreakRotator", BREAKROTATOR),
    ("CanEndTurn", CANENDTURN),
    ("CaptureAndSendPerformanceAnalyticsEvent", CAPTUREANDSENDPERFORMANCEANALYTICSEVENT),
    ("CreateDynamicMaterialInstance", CREATEDYNAMICMATERIALINSTANCE),
    ("DeprojectMousePositionToWorld", DEPROJECTMOUSEPOSITIONTOWORLD),
    ("Destroy Show Case Hand Card Utility", DESTROY_SHOW_CASE_HAND_CARD_UTILITY),
    ("DisconnectSession", DISCONNECTSESSION),
    ("Display playing against text", DISPLAY_PLAYING_AGAINST_TEXT),
    ("Do on Turn Ended", DO_ON_TURN_ENDED),
    ("EnableInput", ENABLEINPUT),
    ("End Match Safety", END_MATCH_SAFETY),
    ("Explosion Particle Test", EXPLOSION_PARTICLE_TEST),
    ("FatalHeartbeat", FATALHEARTBEAT),
    ("FinishedEvaluatingActionsForReconnect", FINISHEDEVALUATINGACTIONSFORRECONNECT),
    ("Get Enemy Player Name", GET_ENEMY_PLAYER_NAME),
    ("Get Faction Icon 256 Air", GET_FACTION_ICON_256_AIR),
    ("Get Language Enum From Culture String", GET_LANGUAGE_ENUM_FROM_CULTURE_STRING),
    ("Get Server UTC", GET_SERVER_UTC),
    ("Get Start Of Turn Spawn Cards", GET_START_OF_TURN_SPAWN_CARDS),
    ("GetActiveSide", GETACTIVESIDE),
    ("GetActorBounds", GETACTORBOUNDS),
    ("GetClientSideHandLocation", GETCLIENTSIDEHANDLOCATION),
    ("GetEnemyPlayerBoardItem", GETENEMYPLAYERBOARDITEM),
    ("GetFullscreenMode", GETFULLSCREENMODE),
    ("GetMainTexture", GETMAINTEXTURE),
    ("GetNextAction", GETNEXTACTION),
    ("GetOnPlayedFromHandVisuals", GETONPLAYEDFROMHANDVISUALS),
    ("GetOverallScalabilityLevel", GETOVERALLSCALABILITYLEVEL),
    ("GetTimelineLength", GETTIMELINELENGTH),
    ("GetWidget", GETWIDGET),
    ("Initialize Multiplayer Variables", INITIALIZE_MULTIPLAYER_VARIABLES),
    ("IsHovered", ISHOVERED),
    ("IsValidSoftObjectReference", ISVALIDSOFTOBJECTREFERENCE),
    ("K2_AddActorLocalRotation", K2_ADDACTORLOCALROTATION),
    ("K2_AddActorWorldOffset", K2_ADDACTORWORLDOFFSET),
    ("K2_AddLocalRotation", K2_ADDLOCALROTATION),
    ("K2_DestroyActor", K2_DESTROYACTOR),
    ("K2_DestroyComponent", K2_DESTROYCOMPONENT),
    ("K2_GetComponentToWorld", K2_GETCOMPONENTTOWORLD),
    ("K2_SetActorLocation", K2_SETACTORLOCATION),
    ("K2_SetActorRelativeLocation", K2_SETACTORRELATIVELOCATION),
    ("K2_SetActorRelativeTransform", K2_SETACTORRELATIVETRANSFORM),
    ("K2_SetActorRotation", K2_SETACTORROTATION),
    ("K2_SetActorTransform", K2_SETACTORTRANSFORM),
    ("K2_SetRelativeLocation", K2_SETRELATIVELOCATION),
    ("K2_SetRelativeRotation", K2_SETRELATIVEROTATION),
    ("K2_SetWorldTransform", K2_SETWORLDTRANSFORM),
    ("Lerp", LERP),
    ("LogPlayerEvent", LOGPLAYEREVENT),
    ("NotEqual_RotatorRotator", NOTEQUAL_ROTATORROTATOR),
    ("NotEqual_Vector2DVector2D", NOTEQUAL_VECTOR2DVECTOR2D),
    ("On Card Healed", ON_CARD_HEALED),
    ("OnCovertCardPlayedFromHand", ONCOVERTCARDPLAYEDFROMHAND),
    ("OnCustomFieldsReceiveChanges", ONCUSTOMFIELDSRECEIVECHANGES),
    ("OpponentMulliganTimedOut", OPPONENTMULLIGANTIMEDOUT),
    ("PlayWorldCameraShake", PLAYWORLDCAMERASHAKE),
    ("RLerp", RLERP),
    ("Receive Action Discard Multiple Cards", RECEIVE_ACTION_DISCARD_MULTIPLE_CARDS),
    ("Receive Action XAction Card to Draw Selected", RECEIVE_ACTION_XACTION_CARD_TO_DRAW_SELECTED),
    ("ReconnectDoMulligan", RECONNECTDOMULLIGAN),
    ("RemoveFromParent", REMOVEFROMPARENT),
    ("RequestRenderUpdate", REQUESTRENDERUPDATE),
    ("ResetVariablesForResync", RESETVARIABLESFORRESYNC),
    ("SaveDeckCards", SAVEDECKCARDS),
    ("SelectTransform", SELECTTRANSFORM),
    ("Send Log Event", SEND_LOG_EVENT),
    ("SendCardsToMulligan", SENDCARDSTOMULLIGAN),
    ("Set Card Help Transform", SET_CARD_HELP_TRANSFORM),
    ("Set Cardback References to Controller and Load", SET_CARDBACK_REFERENCES_TO_CONTROLLER_AND_LOAD),
    ("SetActorHiddenInGame", SETACTORHIDDENINGAME),
    ("SetActorRelativeScale3D", SETACTORRELATIVESCALE3D),
    ("SetActorTickEnabled", SETACTORTICKENABLED),
    ("SetAlignmentInViewport", SETALIGNMENTINVIEWPORT),
    ("SetBoolParameter", SETBOOLPARAMETER),
    ("SetBrushFromTexture", SETBRUSHFROMTEXTURE),
    ("SetComponentTickEnabled", SETCOMPONENTTICKENABLED),
    ("SetEncryptionKey", SETENCRYPTIONKEY_2),
    ("SetFadeIn", SETFADEIN),
    ("SetFadeOut", SETFADEOUT),
    ("SetHorizontalAlignment", SETHORIZONTALALIGNMENT),
    ("SetImageDataTableRow", SETIMAGEDATATABLEROW),
    ("SetIsEnabled", SETISENABLED),
    ("SetMaxDesiredHeight", SETMAXDESIREDHEIGHT),
    ("SetMouseLocation", SETMOUSELOCATION),
    ("SetNiagaraVariableVec3", SETNIAGARAVARIABLEVEC3),
    ("SetPlayRate", SETPLAYRATE),
    ("SetPositionInViewport", SETPOSITIONINVIEWPORT),
    ("SetRelativeScale3D", SETRELATIVESCALE3D),
    ("SetRenderScale", SETRENDERSCALE),
    ("SetRenderTransformPivot", SETRENDERTRANSFORMPIVOT),
    ("SetScalarParameterValue", SETSCALARPARAMETERVALUE),
    ("SetSound", SETSOUND),
    ("SetStructurePropertyByName", SETSTRUCTUREPROPERTYBYNAME),
    ("SetTextRenderColor", SETTEXTRENDERCOLOR),
    ("SetUserSpecifiedScale", SETUSERSPECIFIEDSCALE),
    ("SetVerticalAlignment", SETVERTICALALIGNMENT),
    ("SetWaveParameter", SETWAVEPARAMETER),
    ("Set_AddItems", SET_ADDITEMS),
    ("SpawnDecalAtLocation", SPAWNDECALATLOCATION),
    ("SpectateMatch", SPECTATEMATCH),
    ("StartEvaluatingActionsForReconnect", STARTEVALUATINGACTIONSFORRECONNECT),
    ("TLerp", TLERP),
    ("Toggle Test Mode", TOGGLE_TEST_MODE),
    ("Update ContentBySelectedOffer", UPDATE_CONTENTBYSELECTEDOFFER),
    ("Update Operable Color", UPDATE_OPERABLE_COLOR),
    ("UpdateISBNPacksPurchased", UPDATEISBNPACKSPURCHASED),
    ("getbuffsFromCardsAsJsonString", GETBUFFSFROMCARDSASJSONSTRING),
    ("isAIMatch", ISAIMATCH),
    ("resetLastPingReceivedTime", RESETLASTPINGRECEIVEDTIME),
    ("resetLastPingSentTime", RESETLASTPINGSENTTIME),
    ("CanBeTargetted", CAN_BE_TARGETTED),
    ("Get Is Server Config", GET_IS_SERVER_CONFIG),
    ("OnAfterKreditCostChanged", ON_AFTER_KREDIT_COST_CHANGED),
    ("OnAfterOperationCostChanged", ON_AFTER_OPERATION_COST_CHANGED),
    ("GetLogic", GET_LOGIC),
    ("GetCardFunctions", GET_CARD_FUNCTIONS),
    ("GetBoard", GET_BOARD),
    ("GetOnlineMatch", GET_ONLINE_MATCH),
    ("GetHandLocationBySide", GET_HAND_LOCATION_BY_SIDE),
    ("Array_RandomFromStream", ARRAY_RANDOM_FROM_STREAM),
];

/// Resolve a blueprint math/call name to its builtin id (what the Python emitter does when it writes `b<id>`).
pub fn id_of(name: &str) -> Option<u16> {
    ALL.iter().find(|(n, _)| *n == name).map(|(_, id)| *id)
}

#[derive(Clone, Copy)]
pub struct Prims;

/// `host.py:174-178` `Split`: `left, sep, right = str(a or '').partition(str(b or ''))`, the two out parameters get
/// left/right and the return value is `bool(sep)`. It is the one primitive that needs `Prim::DoneMulti` (ret + 2 outs).
fn split_prim(arena: &mut Arena, ctx: &crate::vm::PrimsCtx, args: &[Value]) -> crate::vm::Prim {
    let text = match args.first() {
        Some(value) => text_arg(arena, ctx, value),
        None => String::new(),
    };
    let separator = match args.get(1) {
        Some(value) => text_arg(arena, ctx, value),
        None => String::new(),
    };
    // Python's str.partition("") raises; the reference host passes the separator through str(b or '') and would crash,
    // so an empty separator is treated as "not found" instead of aborting the effect.
    let (left, right, found) = if separator.is_empty() {
        (text, String::new(), false)
    } else {
        match text.find(&separator) {
            Some(position) => (
                text[..position].to_string(),
                text[position + separator.len()..].to_string(),
                true,
            ),
            None => (text, String::new(), false),
        }
    };
    let left_value = dynamic_text(arena, ctx, &left);
    let right_value = dynamic_text(arena, ctx, &right);
    crate::vm::Prim::DoneMulti(vec![Value::Bool(found), left_value, right_value])
}

/// `host_prims_a.py:306-331` `CanBeTargetted`: the card's own "may be targeted" decision. The only rule the reference
/// host knows is the `cantBeTargetedByEnemyOrder` ability token; four out parameters carry canIt/Reason/p1/p2.
fn can_be_targetted_prim(arena: &mut Arena, ctx: &crate::vm::PrimsCtx, args: &[Value]) -> crate::vm::Prim {
    let target = args.first();
    let by = args.get(1);
    let mut can = true;
    let mut reason = String::new();
    let mut parameter = String::new();
    if let (Some(target), Some(by)) = (target, by) {
        if let (Some(target_card), Some(by_card)) = (state_card(arena, ctx, target), state_card(arena, ctx, by)) {
            if by_card.kind.is_order()
                && by_card.owner != target_card.owner
                && contains_ci(&ability_of(arena, ctx, target), "cantBeTargetedByEnemyOrder")
            {
                can = false;
                reason = "cant_be_targeted_by_enemy_orders".to_string();
                parameter = by_card.def_id.clone();
            }
        }
    }
    crate::vm::Prim::DoneMulti(vec![
        Value::None,
        Value::Bool(can),
        dynamic_text(arena, ctx, &reason),
        dynamic_text(arena, ctx, &parameter),
        dynamic_text(arena, ctx, ""),
    ])
}

/// `host_prims_a.py:289-303` `GetCombatKeywords`: two out parameters (the keyword array, then its length); there is no
/// return value, so both values go to the out slots through `Prim::DoneMulti`.
fn combat_keywords_prim(arena: &mut Arena, ctx: &crate::vm::PrimsCtx, args: &[Value]) -> crate::vm::Prim {
    use crate::state::kw;
    let mut names = Vec::new();
    if let Some(card) = state_card(arena, ctx, &args[0]) {
        for (name, bit) in [
            ("Fury", kw::FURY),
            ("Guard", kw::GUARD),
            ("Ambush", kw::AMBUSH),
            ("Blitz", kw::BLITZ),
            ("Shock", kw::SHOCK),
        ] {
            if card.keywords & bit != 0 {
                names.push(dynamic_text(arena, ctx, name));
            }
        }
    }
    let count = Value::Int(names.len() as i32);
    crate::vm::Prim::DoneMulti(vec![Value::List(arena.alloc_list(names)), count])
}

// --- static-card mirror helpers (`host_base.py:535-583` `obj_static`) --------------------------------------------

fn static_text(arena: &mut Arena, ctx: &crate::vm::PrimsCtx, obj: crate::value::ObjId, name: &str, text: &str) {
    let field = intern_dynamic(arena, ctx, name);
    let value = dynamic_text(arena, ctx, text);
    if let Some(field) = field {
        arena.set_var(obj, field, value);
    }
}

fn static_bool(arena: &mut Arena, ctx: &crate::vm::PrimsCtx, obj: crate::value::ObjId, name: &str, value: bool) {
    if let Some(field) = intern_dynamic(arena, ctx, name) {
        arena.set_var(obj, field, Value::Bool(value));
    }
}

fn static_num(arena: &mut Arena, ctx: &crate::vm::PrimsCtx, obj: crate::value::ObjId, name: &str, value: i32) {
    if let Some(field) = intern_dynamic(arena, ctx, name) {
        arena.set_var(obj, field, Value::Int(value));
    }
}

/// `host_base.py:547-576` `obj_static` / `_seed_cdo_fields`: the class defaults of a card definition written onto a
/// blueprint object. This is an approximation of the C++/C# CDO seeding: the CDO scalars (bool / int32 / string) from
/// `raw` and the declared trigger ids are written to the static card object.
fn write_static_defaults(
    arena: &mut Arena,
    ctx: &crate::vm::PrimsCtx,
    obj: crate::value::ObjId,
    def: &crate::carddb::CardDef,
) {
    let id = def.id.clone();
    static_text(arena, ctx, obj, "defId", &id);
    static_text(arena, ctx, obj, "name", &id);
    if let Some(field) = intern_dynamic(arena, ctx, "usedTriggers") {
        let triggers = def.used_triggers.iter()
            .filter_map(|name| crate::host_invoke::trigger_id(name))
            .map(Value::Int).collect();
        let list = arena.alloc_list(triggers);
        arena.set_var(obj, field, Value::List(list));
    }
    static_num(arena, ctx, obj, "attack", def.attack);
    static_num(arena, ctx, obj, "defense", def.defense);
    static_num(arena, ctx, obj, "maxDefense", def.defense);
    static_num(arena, ctx, obj, "kredits", def.kredits);
    static_num(arena, ctx, obj, "operationCost", def.operation_cost);
    static_num(arena, ctx, obj, "heavyArmor", def.heavy_armor);
    static_num(arena, ctx, obj, "range", def.range);
    static_num(arena, ctx, obj, "type", crate::carddb::client_type(def.kind));
    static_num(arena, ctx, obj, "rarity", crate::carddb::client_rarity(def.rarity));
    static_num(arena, ctx, obj, "faction", crate::carddb::client_faction(&def.faction));
    static_num(arena, ctx, obj, "cardSet", crate::carddb::client_card_set(&def.card_set));
    static_text(arena, ctx, obj, "customName", "");

    // `_seed_cdo_fields`: every CDO scalar becomes a blueprint variable
    if let serde_json::Value::Object(map) = &def.raw {
        for (key, value) in map {
            match value {
                serde_json::Value::Bool(flag) => static_bool(arena, ctx, obj, key, *flag),
                serde_json::Value::Number(number) => {
                    if let Some(number) = number.as_i64() {
                        if i32::try_from(number).is_ok() {
                            static_num(arena, ctx, obj, key, number as i32);
                        }
                    }
                }
                serde_json::Value::String(text) if !text.is_empty() => static_text(arena, ctx, obj, key, text),
                _ => {}
            }
        }
    }
    // Raw CDO exports spell enum values as strings; blueprint fields are byte enums.
    static_num(arena, ctx, obj, "rarity", crate::carddb::client_rarity(def.rarity));
    static_num(arena, ctx, obj, "faction", crate::carddb::client_faction(&def.faction));
    static_num(arena, ctx, obj, "cardSet", crate::carddb::client_card_set(&def.card_set));
    // `_write_keywords` reads the named has* variables, not the bitfield
    use crate::state::kw;
    for (name, bit) in [
        ("hasGuard", kw::GUARD),
        ("hasBlitz", kw::BLITZ),
        ("hasSmokescreen", kw::SMOKESCREEN),
        ("hasAmbush", kw::AMBUSH),
        ("hasMobilize", kw::MOBILIZE),
        ("hasFury", kw::FURY),
        ("hasCovert", kw::COVERT),
        ("hasVeteran", kw::VETERAN),
        ("hasDeployment", kw::DEPLOYMENT),
        ("hasHeavyArmor", kw::HEAVY_ARMOR),
        ("hasShock", kw::SHOCK),
        ("hasImmune", kw::IMMUNE),
        ("hasPincer", kw::PINCER),
    ] {
        static_bool(arena, ctx, obj, name, def.keywords & bit != 0);
    }
}

/// `host_prims_a.py:799-802` `GetStaticCard`: a synthetic card object for a definition. The Python host caches one per
/// definition and gives it a negative `cardID`; the negative index keeps the same "never an engine instance id" property.
fn static_card_value(arena: &mut Arena, ctx: &crate::vm::PrimsCtx, def: &crate::carddb::CardDef) -> Value {
    let class = intern_dynamic(arena, ctx, "BaseCardObject_C").unwrap_or(0);
    let obj = arena.alloc(crate::value::Obj::new(class));
    static_num(arena, ctx, obj, "side", 0);
    let sequence = ctx
        .db
        .and_then(|db| db.index_of(&def.id))
        .map(|index| -(index as i32) - 1)
        .unwrap_or(-1);
    static_num(arena, ctx, obj, "cardID", sequence);
    write_static_defaults(arena, ctx, obj, def);
    Value::Obj(obj)
}

/// `host_prims_a.py:739-755` `SpawnObject`: a card object built from the class' `defId` template, `cardID`/`side`
/// cleared. The Python host deep-copies `obj_static`; the class name becomes `<def id>_C`.
fn spawn_object_value(
    arena: &mut Arena,
    ctx: &crate::vm::PrimsCtx,
    class_value: &Value,
) -> Value {
    let Value::Obj(class_obj) = class_value else { return Value::None };
    let def_field = intern_dynamic(arena, ctx, "defId");
    let def_id = match def_field {
        Some(field) => match arena.get_var(*class_obj, field) {
            Value::Str(id) => text_of(arena, ctx, id),
            _ => String::new(),
        },
        None => String::new(),
    };
    if !def_id.is_empty() {
        if let Some(def) = ctx.db.and_then(|db| db.resolve(&def_id)) {
            let def = def.clone();
            let Value::Obj(obj) = static_card_value(arena, ctx, &def) else { return Value::None };
            let class = intern_dynamic(arena, ctx, &format!("{}_C", def.id));
            if let Some(class) = class {
                if let Some(object) = arena.obj_mut(obj) {
                    object.class = class;
                }
            }
            static_num(arena, ctx, obj, "cardID", 0);
            static_num(arena, ctx, obj, "side", 0);
            return Value::Obj(obj);
        }
    }
    // no definition: `className.removesuffix('_C') + '_C'`
    let class_field = intern_dynamic(arena, ctx, "className");
    let class_name = match class_field {
        Some(field) => match arena.get_var(*class_obj, field) {
            Value::Str(id) => text_of(arena, ctx, id),
            _ => String::new(),
        },
        None => String::new(),
    };
    let class_name = format!("{}_C", class_name.trim_end_matches("_C"));
    let class = intern_dynamic(arena, ctx, &class_name).unwrap_or(0);
    Value::Obj(arena.alloc(crate::value::Obj::new(class)))
}

/// `host_prims_a.py:708-714` `GetDataTableRowFromName` + `DataTables.TryGetRow` (core.py:471-518). The reference host only
/// registers `kreditCombinationsUSUnits`, so every other table/row reads as not-found. The row object carries the combos;
/// the reference wraps each triple in a `Vec3`, the IR has no vector type, so the triples are plain int lists (documented
/// approximation - the consumer is presentation text).
fn data_table_row_prim(arena: &mut Arena, ctx: &crate::vm::PrimsCtx, args: &[Value]) -> crate::vm::Prim {
    let table = match args.get(1) {
        Some(Value::Obj(id)) => arena.obj(*id)
            .map(|obj| text_of(arena, ctx, obj.class))
            .unwrap_or_default(),
        Some(value) => text_arg(arena, ctx, value),
        None => String::new(),
    };
    let row_name = match args.get(2) {
        Some(value) => text_arg(arena, ctx, value),
        None => String::new(),
    };
    let mut row: Option<Vec<Vec<i32>>> = None;
    if table == "kreditCombinationsUSUnits" {
        if let Ok(n) = row_name.trim().parse::<i32>() {
            let mut combos = Vec::new();
            let mut x = n - 2;
            while x >= 1 {
                let mut y = x.min(n - x - 1);
                while y >= 1 {
                    let z = n - x - y;
                    if !(z < 1 || z > y) {
                        combos.push(vec![x, y, z]);
                    }
                    y -= 1;
                }
                x -= 1;
            }
            row = Some(combos);
        }
    }
    match row {
        Some(combos) => {
            let class = intern_dynamic(arena, ctx, "DataTableRow").unwrap_or(0);
            let obj = arena.alloc(crate::value::Obj::new(class));
            let rows: Vec<Value> = combos
                .iter()
                .map(|triple| {
                    let items = triple.iter().map(|n| Value::Int(*n)).collect::<Vec<_>>();
                    Value::List(arena.alloc_list(items))
                })
                .collect();
            let list = Value::List(arena.alloc_list(rows));
            for field in ["combos", "combos_4_561CC77D4BB75053570144B4E1CA91A4"] {
                if let Some(field) = intern_dynamic(arena, ctx, field) {
                    arena.set_var(obj, field, list.clone());
                }
            }
            crate::vm::Prim::DoneMulti(vec![Value::Bool(true), Value::Obj(obj)])
        }
        None => crate::vm::Prim::DoneMulti(vec![Value::Bool(false), Value::None]),
    }
}

impl crate::vm::Builtins for Prims {
    fn clone_for_simulation(&self) -> Option<Box<dyn crate::vm::Builtins>> {
        Some(Box::new(*self))
    }

    fn call(&mut self, id: u16, args: &[Value], arena: &mut Arena, ctx: &mut crate::vm::PrimsCtx) -> crate::vm::Prim {
        if std::env::var_os("KARDS_SCRY_ARRAY_TRACE").is_some()
            && ctx.current_fn.is_some_and(|name| name.ends_with(".ExecuteScryingEffectBySide"))
            && matches!(id, ARRAY_ADD | ARRAY_INSERT | ARRAY_REMOVE_ITEM)
        {
            let name = ALL.iter().find(|(_, prim)| *prim == id).map(|(name, _)| *name).unwrap_or("?");
            let items = match args.first() { Some(Value::List(list)) => arena.list(*list).to_vec(), _ => vec![] };
            eprintln!("[scry-array] {name} args={args:?} before={items:?}");
        }
        if std::env::var("KARDS_PRIM_TRACE").is_ok() {
            let name = ALL.iter().find(|(_, v)| *v == id).map(|(n, _)| *n).unwrap_or("?");
            eprintln!("[prim] id={} name={}", id, name);
        }
        if id == SPLIT {
            return split_prim(arena, ctx, args);
        }
        if id == MINOFINTARRAY {
            let items = match args.first() {
                Some(Value::List(id)) => arena.list(*id),
                _ => &[],
            };
            let mut minimum: Option<(usize, i32)> = None;
            for (index, item) in items.iter().enumerate() {
                let value = item.as_int();
                if minimum.is_none_or(|(_, current)| value < current) {
                    minimum = Some((index, value));
                }
            }
            let (index, value) = minimum.map(|(index, value)| (index as i32, value)).unwrap_or((-1, 0));
            return crate::vm::Prim::DoneMulti(vec![Value::None, Value::Int(index), Value::Int(value)]);
        }
        if id == ARRAY_RANDOM_FROM_STREAM {
            let items = match args.first() {
                Some(Value::List(id)) => arena.list(*id).to_vec(),
                _ => Vec::new(),
            };
            if items.is_empty() {
                return crate::vm::Prim::DoneMulti(vec![Value::None, Value::None, Value::Int(-1)]);
            }
            let last = items.len() as i32 - 1;
            let index = match stream_handle(ctx, args.get(1)) {
                Some(stream) => ctx.state.random_streams[stream].range(0, last),
                None => ctx.state.client_random.range(0, last),
            };
            return crate::vm::Prim::DoneMulti(vec![Value::None, items[index as usize].clone(), Value::Int(index)]);
        }
        if id == GET_COMBAT_KEYWORDS {
            return combat_keywords_prim(arena, ctx, args);
        }
        if id == GET_DATA_TABLE_ROW_FROM_NAME {
            return data_table_row_prim(arena, ctx, args);
        }
        if matches!(id, GET_PLAYING_SIDE | GET_CLIENT_SIDE | GET_OPPONENT_SIDE) {
            // host_prims_c.py:104-106 return `(None, side)`: no return value, the side goes to the out parameter.
            let current = ctx.state.current as i32;
            let side = match id {
                GET_OPPONENT_SIDE => match current {
                    1 => 2,
                    2 => 1,
                    other => 3 - other,
                },
                _ => current,
            };
            return crate::vm::Prim::DoneMulti(vec![Value::None, Value::Int(side)]);
        }
        if id == GET_GAME_STATE {
            // host_prims_b.py:235-239 `prim_get_game_state` returns `(None, h.game_state_ref)`: the BP_GameState_Battle
            // singleton the host built (host_invoke.rs `singleton_named`), delivered through the out parameter.
            let game_state = host_singleton(arena, ctx, "BP_GameState_Battle_C");
            return crate::vm::Prim::DoneMulti(vec![Value::None, game_state]);
        }
        if matches!(id, GET_LOGIC | GET_CARD_FUNCTIONS | GET_BOARD | GET_ONLINE_MATCH) {
            let class = match id {
                GET_LOGIC => "BP_Logic_C",
                GET_CARD_FUNCTIONS => "BP_CardFunctions_C",
                GET_BOARD => "BP_Board_C",
                _ => "BP_OnlineMatch_C",
            };
            return crate::vm::Prim::DoneMulti(vec![Value::None, host_singleton(arena, ctx, class)]);
        }
        if id == GET_HAND_LOCATION_BY_SIDE {
            // EngineHost.math runs the blueprint helper and returns its out value.
            return crate::vm::Prim::Done(Value::Int(if args.first().map(Value::as_int) == Some(1) { 3 } else { 4 }));
        }
        if id == GET_STATIC_KREDITS {
            // host.py:179-183: `CardDb.resolve(token).kredits` goes to the out pin (None return value); the blueprint
            // passes the card name (`H.iv(card,"name")`), and the reference resolves it by id/name/title.
            let token = match args.get(0) {
                Some(Value::Str(id)) => text_of(arena, ctx, *id),
                Some(other) => text_arg(arena, ctx, other),
                None => String::new(),
            };
            let kredits = ctx
                .db
                .and_then(|db| db.resolve(&token))
                .map(|def| def.kredits)
                .or_else(|| card_def(arena, ctx, &args[0]).map(|def| def.kredits))
                .unwrap_or(0);
            return crate::vm::Prim::DoneMulti(vec![Value::None, Value::Int(kredits)]);
        }
        if id == GET_IS_SERVER_CONFIG {
            // host_prims_a.py:530-532 `Get Is Server Config`: a headless match is never the server-config editor; the
            // reference host answers its out parameter `false` (no return value).
            return crate::vm::Prim::DoneMulti(vec![Value::None, Value::Bool(false)]);
        }
        if matches!(id, ENUM_COMPARE_SIDE | ENUM_COMPARE_FACTION | ENUM_COMPARE_CARD_LOCATION) {
            // library.py:46 returns the bool; host.py math applies the branch-style out pin (`0` = equal, `1` = not equal,
            // consumed by the K2Node_SwitchEnum `NotEqual_ByteByte(out, n)` sequence).
            let equal = python_eq(arena, ctx, args.get(0).unwrap_or(&Value::None), args.get(1).unwrap_or(&Value::None));
            return crate::vm::Prim::DoneMulti(vec![Value::Bool(equal), Value::Int(if equal { 0 } else { 1 })]);
        }
        if id == CAN_BE_TARGETTED {
            return can_be_targetted_prim(arena, ctx, args);
        }
        crate::vm::Prim::Done(match id {
            ADD_INT_INT => Value::Int(args[0].as_int() + args[1].as_int()),
            LESS_INT_INT => Value::Bool(args[0].as_int() < args[1].as_int()),
            GREATER_INT_INT => Value::Bool(args[0].as_int() > args[1].as_int()),
            // FName equality: Python compares names by value; run-time interned strings may carry a different id than
            // the same text loaded from the program table, so compare the text (python_eq handles both).
            EQUAL_EQUAL_NAME_NAME => Value::Bool(python_eq(arena, ctx, &args[0], &args[1])),
            EQUAL_EQUAL_BYTE_BYTE => Value::Bool(args[0].as_int() == args[1].as_int()),
            // `IsValid(Object)`: everything but None is a live object in the Python host's model
            // host_prims_a.py:79-83 `IsValid`: static Kismet call `IsValid(object)`; the Python host reads a[1] (a[0] is
            // the receiver slot, null for a static call). Everything but None is a live object in this host's model.
            IS_VALID => {
                let target = args.get(1).unwrap_or(&Value::None);
                let valid = state_card(arena, ctx, target).is_some()
                    || match target {
                        Value::Obj(id) => arena
                            .obj(*id)
                            .map(|obj| obj.class != 0 || !obj.vars.is_empty())
                            .unwrap_or(false),
                        other => !other.is_none(),
                    };
                Value::Bool(valid)
            }
            // `GetOppositeSide`: the Python primitive reads the card's owner; objects carry it as a `side` variable
            GET_OPPOSITE_SIDE => {
                let side = match &args[0] {
                    Value::Obj(id) => match arena.side_field {
                        Some(field) => arena.get_var(*id, field).as_int(),
                        None => 0,
                    },
                    other => other.as_int(),
                };
                Value::Int(if side == 1 { 2 } else if side == 2 { 1 } else { 0 })
            }
            EQUAL_EQUAL_INT_INT => Value::Bool(args[0].as_int() == args[1].as_int()),
            NOT_EQUAL_INT_INT => Value::Bool(args[0].as_int() != args[1].as_int()),
            NOT_PRE_BOOL => Value::Bool(!args[0].as_bool()),
            BOOLEAN_AND => Value::Bool(args[0].as_bool() && args[1].as_bool()),
            BOOLEAN_OR => Value::Bool(args[0].as_bool() || args[1].as_bool()),
            LESS_EQUAL_INT_INT => Value::Bool(args[0].as_int() <= args[1].as_int()),
            GREATER_EQUAL_INT_INT => Value::Bool(args[0].as_int() >= args[1].as_int()),
            ARRAY_GET => match args[0] {
                Value::List(id) => {
                    let index = args[1].as_int();
                    if index < 0 {
                        Value::None
                    } else {
                        arena.list(id).get(index as usize).cloned().unwrap_or(Value::None)
                    }
                }
                _ => Value::None,
            },
            ARRAY_LENGTH => match args[0] {
                Value::List(id) => Value::Int(arena.list(id).len() as i32),
                _ => Value::Int(0),
            },
            ARRAY_IS_EMPTY => match args[0] {
                Value::List(id) => Value::Bool(arena.list(id).is_empty()),
                Value::None => Value::Bool(true),
                _ => Value::Bool(false),
            },
            ARRAY_ADD => match args[0] {
                Value::List(id) => {
                    if std::env::var("KARDS_GOTCHA_TRACE").is_ok() {
                        eprintln!(
                            "[array-add] {} id={} len={} value={:?}",
                            ctx.current_fn.unwrap_or("<none>"),
                            id,
                            arena.list(id).len(),
                            args[1]
                        );
                    }
                    let list = arena.list_mut(id).expect("valid list id");
                    list.push(args[1].clone());
                    Value::Int(list.len() as i32)
                }
                _ => Value::Int(0),
            },
            // card kind: resolved through the definition table when the object carries a `defId`, else the mirror's
            // own `type` variable (the Python host's `h.card_(obj)` path falls back the same way)
            IS_UNIT => Value::Bool(card_kind(arena, ctx, &args[0]).map(|k| k.is_unit()).unwrap_or(false)),
            IS_ORDER => Value::Bool(card_kind(arena, ctx, &args[0]).map(|k| k.is_order()).unwrap_or(false)),
            IS_LOCATION => Value::Bool(card_kind(arena, ctx, &args[0]).map(|k| k.is_location()).unwrap_or(false)),
            IS_GOTCHA => Value::Bool(card_kind(arena, ctx, &args[0]).map(|k| k == crate::carddb::CardType::Gotcha).unwrap_or(false)),
            // state-backed natives: the first ones that need the game state rather than a single object
            // host_prims_b.py:302-315 — per-side resources
            // card numbers: mutate the engine card and mirror it back to the blueprint object
            // zone queries: the blueprint wants objects, so every engine card in the zone is mirrored on the way out
            // draw N cards: zone movement (deck -> hand) plus one mirror per drawn card, so the blueprint can read them
            DRAW_CARDS_FROM_DECK_BY_SIDE => {
                let side = side_of(args.get(2).map(|v| v.as_int()).unwrap_or(0));
                let count = args.get(3).map(|v| v.as_int()).unwrap_or(0).max(0);
                let mut drawn = Vec::new();
                for _ in 0..count {
                    let Some(card_id) = ctx.state.draw(side) else { break };
                    if let Some(card) = ctx.state.card(card_id).cloned() {
                        let obj = arena.mirror_card(&card);
                        drawn.push(crate::value::Value::Obj(obj));
                    }
                }
                let list = arena.alloc_list(drawn);
                crate::value::Value::List(list)
            }
            GET_CARDS_ON_BOARD_BY_SIDE => zone_list(arena, ctx, side_of(args.get(1).map(|v| v.as_int()).unwrap_or(0)), 0),
            GET_CARDS_IN_HAND_BY_SIDE => zone_list(arena, ctx, side_of(args.get(1).map(|v| v.as_int()).unwrap_or(0)), 1),
            GET_DECK_BY_SIDE => zone_list(arena, ctx, side_of(args.get(1).map(|v| v.as_int()).unwrap_or(0)), 2),
            // host_prims_a.py — a card is damaged when its defense is below its maximum
            // BlueprintJson helpers store JSON as compact text. Mirror `json_bp.py`: scalar constructors are identities;
            // field operations parse/update/serialize objects, while malformed input reads as an absent field.
            JSON_MAKE_INT | JSON_MAKE_STRING | JSON_MAKE_BOOL | JSON_MAKE_FLOAT => {
                // identity on the value, which is the last argument (`a[1]` in the Python host, where `a[0]` is the
                // receiver)
                args.last().cloned().unwrap_or(Value::None)
            }
            JSON_MAKE_FIELD => {
                let raw = args.get(1).map(|v| text_arg(arena, ctx, v)).unwrap_or_default();
                let mut object = serde_json::from_str::<serde_json::Value>(&raw).ok()
                    .and_then(|v| v.as_object().cloned()).unwrap_or_default();
                let key = args.get(2).map(|v| text_arg(arena, ctx, v)).unwrap_or_default();
                let value = args.get(3).map(|v| value_to_json(arena, ctx, v)).unwrap_or(serde_json::Value::Null);
                object.insert(key, value);
                dynamic_text(arena, ctx, &serde_json::Value::Object(object).to_string())
            }
            CONV_JSON_OBJECT_TO_JSON_VALUE => {
                let raw = args.get(1).map(|v| text_arg(arena, ctx, v)).unwrap_or_default();
                let key = args.get(2).map(|v| text_arg(arena, ctx, v)).unwrap_or_default();
                match serde_json::from_str::<serde_json::Value>(&raw).ok().and_then(|v| v.get(&key).cloned()) {
                    Some(serde_json::Value::Bool(v)) => Value::Bool(v),
                    Some(serde_json::Value::Number(v)) => v.as_i64()
                        .map(|n| Value::Int(n as i32))
                        .or_else(|| v.as_f64().map(|n| Value::Float(n as f32)))
                        .unwrap_or(Value::None),
                    Some(serde_json::Value::String(v)) => dynamic_text(arena, ctx, &v),
                    Some(serde_json::Value::Array(v)) => {
                        let values = v.iter().map(|entry| json_to_value(arena, ctx, entry)).collect();
                        Value::List(arena.alloc_list(values))
                    }
                    _ => Value::None,
                }
            }
            JSON_MAKE_ARRAY => {
                let values = match args.get(1) {
                    Some(Value::List(id)) => arena.list(*id).to_vec(),
                    Some(Value::Str(_)) => {
                        let raw = args.get(1).map(|v| text_arg(arena, ctx, v)).unwrap_or_default();
                        serde_json::from_str::<serde_json::Value>(&raw).ok()
                            .and_then(|v| v.as_array().cloned())
                            .unwrap_or_default()
                            .iter()
                            .map(|entry| json_to_value(arena, ctx, entry))
                            .collect()
                    }
                    _ => Vec::new(),
                };
                Value::List(arena.alloc_list(values))
            }
            JSON_HAS_FIELD | JSON_HAS_TYPED_FIELD => {
                let raw = args.get(1).map(|v| text_arg(arena, ctx, v)).unwrap_or_default();
                let key = args.get(2).map(|v| text_arg(arena, ctx, v)).unwrap_or_default();
                let value = serde_json::from_str::<serde_json::Value>(&raw).ok().and_then(|v| v.get(&key).cloned());
                let expected = args.get(3).map(Value::as_int).unwrap_or(0);
                Value::Bool(value.is_some_and(|v| id == JSON_HAS_FIELD || match v {
                    serde_json::Value::Null => expected == 1,
                    serde_json::Value::String(_) => expected == 2,
                    serde_json::Value::Number(_) => expected == 3,
                    serde_json::Value::Bool(_) => expected == 4,
                    serde_json::Value::Array(_) => expected == 5,
                    serde_json::Value::Object(_) => expected == 6,
                }))
            }
            JSON_REMOVE_FIELD => {
                // BlueprintJsonLibrary.JsonRemoveField replaces an invalid input with an empty object,
                // removes the named key, then returns the serialized object. Returning None here
                // silently erased every custom field (including Garrison's `wasAttacked` marker).
                let raw = args.get(1).map(|v| text_arg(arena, ctx, v)).unwrap_or_default();
                let key = args.get(2).map(|v| text_arg(arena, ctx, v)).unwrap_or_default();
                let mut object = serde_json::from_str::<serde_json::Value>(&raw).ok()
                    .and_then(|v| v.as_object().cloned()).unwrap_or_default();
                object.remove(&key);
                dynamic_text(arena, ctx, &serde_json::Value::Object(object).to_string())
            }
            CONV_JSON_VALUE_TO_ARRAY => {
                let values = match args.get(1) {
                    Some(Value::List(id)) => arena.list(*id).to_vec(),
                    Some(value) => {
                        let raw = text_arg(arena, ctx, value);
                        serde_json::from_str::<serde_json::Value>(&raw).ok()
                            .and_then(|v| v.as_array().cloned())
                            .unwrap_or_default()
                            .iter()
                            .map(|entry| json_to_value(arena, ctx, entry))
                            .collect()
                    }
                    None => Vec::new(),
                };
                Value::List(arena.alloc_list(values))
            }
            // host_prims_b.py: Clear (4th real argument) sets the cost, otherwise it adds
            CAMPAIGN_ADD_KREDIT_COST => {
                let value = args.get(1).map(|v| v.as_int()).unwrap_or(0);
                let clear = args.get(3).map(|v| v.as_bool()).unwrap_or(false);
                write_card(arena, ctx, &args[0], |c| {
                    if clear {
                        c.kredit_cost = value;
                    } else {
                        c.kredit_cost += value;
                    }
                });
                Value::None
            }
            // Blueprints keep temporary operation-cost changes in the mirror's buff field.
            GET_TOTAL_OPERATION_COST => {
                let base = match mirror_field_value(arena, ctx, &args[0], "operationCost") {
                    Value::None => card_def(arena, ctx, &args[0]).map(|d| d.operation_cost).unwrap_or(0),
                    value => value.as_int(),
                };
                let modifier = mirror_field_value(arena, ctx, &args[0], "operationCostBuff").as_int();
                Value::Int(base.saturating_add(modifier).max(0))
            }
            // the ability marker is written into the mirror's customName1 by the card itself
            CAN_MOVE_AND_ATTACK_IN_THE_SAME_TURN => {
                let name = mirror_text(arena, ctx, &args[0], "customName1").to_lowercase();
                Value::Bool(name.contains("canmoveandattackinthesameturn"))
            }
            // host_prims_b.py `make_card_veteran`: `c.veteran = True`
            MAKE_CARD_VETERAN => {
                // The notifier receiver occupies slot 0; the card is the first explicit argument.
                let target = args.get(1).filter(|value| state_card(arena, ctx, value).is_some()).unwrap_or(&args[0]);
                write_card(arena, ctx, target, |c| c.veteran = true);
                Value::None
            }
            // headless: the UI text object and the error reporter have no simulation effect
            GET_EMPTY_TEXT => Value::None,
            REPORT_ERROR => Value::None,
            // host_prims_b.py:235-243 `prim_get_game_mode`: `return h.logic` (the BP_Logic singleton the host created).
            // `GetGameState` is handled in the DoneMulti preamble: it is `(None, h.game_state_ref)`.
            GET_GAME_MODE => host_singleton(arena, ctx, "BP_Logic_C"),
            // host_prims_a.py:597-601 / host_prims_b.py:260-263: these natives queue the cost-changed trigger; a primitive
            // cannot dispatch (it may already be inside a trigger), so the event goes on the pending queue the session
            // drains, exactly like the state's other events (state.rs `PendingEvent`).
            ON_AFTER_KREDIT_COST_CHANGED => {
                let card_id = state_card(arena, ctx, &args[0]).map(|card| card.id);
                if let Some(source) = card_id {
                    ctx.state.pending.push(crate::state::PendingEvent {
                        event: "OnOtherCardKreditCostChanged".to_string(),
                        source,
                        self_only: false,
                    });
                }
                Value::None
            }
            ON_AFTER_OPERATION_COST_CHANGED => {
                let card_id = state_card(arena, ctx, &args[0]).map(|card| card.id);
                if let Some(source) = card_id {
                    ctx.state.pending.push(crate::state::PendingEvent {
                        event: "OnAfterOtherCardOperactionCostChanged".to_string(),
                        source,
                        self_only: false,
                    });
                }
                Value::None
            }
            // the card's rules text from the definition table; `GetStaticText(cardName, out text)` is a static call, so
            // the Python host reads a[1] (a[0] is the receiver slot; the card name is the first real argument)
            GET_STATIC_TEXT => {
                let name = match args.get(1) {
                    Some(Value::Str(s)) => text_of(arena, ctx, *s),
                    Some(Value::Obj(id)) => match arena.card_id_field {
                        Some(f) => match arena.get_var(*id, f) { Value::Str(s) => text_of(arena, ctx, s), _ => String::new() },
                        None => String::new(),
                    },
                    _ => String::new(),
                };
                match ctx.db.and_then(|db| db.get(&name)).map(|d| d.text.clone()) {
                    Some(text) => match intern_dynamic(arena, ctx, &text) {
                        Some(id) => Value::Str(id),
                        None => Value::None,
                    },
                    None => Value::None,
                }
            }
            // Card.cs:79 `total_defense = max(0, defense + buff_defense)`
            // host_prims_b.py:226-232 getTotalDefense: the engine card's total defense; the *host HQ object* has no
            // engine card, so the reference answers the engine's HQ value (player.hq) instead of 0. Without this the
            // HQ fails getTotalDefense(card) > 0 and drops out of every board-card list (GetCardsOnBoardBySide), so
            // damage/attack sweeping "all enemies" silently misses the HQ.
            GET_TOTAL_DEFENSE => {
                let card = state_card(arena, ctx, &args[0]);
                Value::Int(match card {
                    Some(card) => card.total_defense(),
                    None => match &args[0] {
                        Value::Obj(obj) => hq_side_of(arena, ctx, *obj)
                            .map(|side| ctx.state.player(side).hq_defense)
                            .unwrap_or(0),
                        _ => 0,
                    },
                })
            }
            GET_ATTACK_TEMP_BUFF_AMOUNT => Value::Int(state_card(arena, ctx, &args[0]).map(|c| c.buff_attack).unwrap_or(0)),
            // Blueprint stat and cost modifiers share buffsFromCards. Native attack modifiers
            // and granted abilities also have their own per-source ledgers.
            IS_BUFFED_BY_CARD => {
                let instigator = args.get(1).map(Value::as_int).unwrap_or(0);
                let attack_source = state_card(arena, ctx, &args[0]).is_some_and(|card| {
                    card.attack_buff_by_source.get(&instigator).copied().unwrap_or(0) != 0
                        || (card.attack_buff_by_source.is_empty()
                            && card.buff_attack_from_no_source == 0
                            && card.buff_attack != 0)
                });
                let buffs = mirror_field_value(arena, ctx, &args[0], "buffsFromCards");
                let attributed = map_entry_index(arena, ctx, &buffs, &Value::Int(instigator)).is_some();
                let granted = has_any_received_ability_from_card(arena, ctx, &args[0], instigator);
                Value::Bool(attack_source || attributed || granted)
            }
            // zone sizes: static library calls, so args[0] is the side (host_prims_b.py `len(player(side).deck)`)
            GET_DECK_SIZE_BY_SIDE => Value::Int(ctx.state.player(side_of(args.get(1).map(|v| v.as_int()).unwrap_or(0))).deck.len() as i32),
            GET_HAND_SIZE_BY_SIDE => Value::Int(ctx.state.player(side_of(args.get(1).map(|v| v.as_int()).unwrap_or(0))).hand.len() as i32),
            // host_prims_b.py: `stat_add(h, a, "heavyArmor")`
            CAMPAIGN_INCREASE_HEAVY_ARMOR => {
                let delta = args[1].as_int();
                write_card(arena, ctx, &args[0], |c| c.heavy_armor += delta);
                Value::None
            }
            // the op-cost pair writes the *mirror* variable in the Python host, not the engine card
            CAMPAIGN_SET_OP_COST => {
                set_mirror_int(arena, ctx, &args[0], "operationCost", args[1].as_int());
                Value::None
            }
            CAMPAIGN_ADD_OP_COST => {
                let current = mirror_int(arena, ctx, &args[0], "operationCost");
                set_mirror_int(arena, ctx, &args[0], "operationCost", current + args[1].as_int());
                Value::None
            }
            // "attr.lower() in name.lower()" over the mirror's customName1
            CUSTOM_NAME1_HAS_ATTRIBUTE => {
                let name = mirror_text(arena, ctx, &args[0], "customName1");
                let attr = text_of(arena, ctx, match &args[1] { Value::Str(s) => *s, _ => 0 }).to_lowercase();
                Value::Bool(!attr.is_empty() && name.to_lowercase().contains(&attr))
            }
            // split customName2 on ',' dropping empty entries
            GET_CUSTOM_NAME2_ATTRIBUTES => {
                let name = mirror_text(arena, ctx, &args[0], "customName2");
                let mut parts = Vec::new();
                for part in name.split(',') {
                    if part.is_empty() {
                        continue;
                    }
                    parts.push(dynamic_text(arena, ctx, part));
                }
                let list = arena.alloc_list(parts);
                Value::List(list)
            }
            // EngineHost.cs: Left = 5, Right = 6
            GET_SUPPORT_LINE_BY_SIDE => Value::Int(if side_of(args.get(1).map(|v| v.as_int()).unwrap_or(0)) == crate::state::Side::Right { 6 } else { 5 }),
            // host_prims_b.py `stat_add`: attack += v; defense += v **and** max_defense += v (a buff, not damage)
            CAMPAIGN_ADD_AMBUSH => { keyword_edit(arena, ctx, &args[0], crate::state::kw::AMBUSH, true); Value::None }
            CAMPAIGN_ADD_BLITZ => { keyword_edit(arena, ctx, &args[0], crate::state::kw::BLITZ, true); Value::None }
            CAMPAIGN_ADD_FURY => { keyword_edit(arena, ctx, &args[0], crate::state::kw::FURY, true); Value::None }
            CAMPAIGN_ADD_GUARD => { keyword_edit(arena, ctx, &args[0], crate::state::kw::GUARD, true); Value::None }
            CAMPAIGN_ADD_MOBILIZE => { keyword_edit(arena, ctx, &args[0], crate::state::kw::MOBILIZE, true); Value::None }
            CAMPAIGN_ADD_SMOKESCREEN => { keyword_edit(arena, ctx, &args[0], crate::state::kw::SMOKESCREEN, true); Value::None }
            CAMPAIGN_REMOVE_MOBILIZE => { keyword_edit(arena, ctx, &args[0], crate::state::kw::MOBILIZE, false); Value::None }
            CAMPAIGN_REMOVE_SMOKESCREEN => { keyword_edit(arena, ctx, &args[0], crate::state::kw::SMOKESCREEN, false); Value::None }
            CAMPAIGN_ADD_ATTACK => {
                let delta = args[1].as_int();
                write_card(arena, ctx, &args[0], |c| c.attack += delta);
                Value::None
            }
            CAMPAIGN_ADD_DEFENSE => {
                let delta = args[1].as_int();
                write_card(arena, ctx, &args[0], |c| {
                    c.defense += delta;
                    c.max_defense += delta;
                });
                Value::None
            }
            IS_DAMAGED => Value::Bool(
                state_card(arena, ctx, &args[0]).map(|c| c.defense < c.max_defense).unwrap_or(false),
            ),
            GET_MAX_DEFENSE => Value::Int(state_card(arena, ctx, &args[0]).map(|c| c.max_defense).unwrap_or(0)),
            SET_MAX_DEFENSE => {
                let value = args[1].as_int();
                write_card(arena, ctx, &args[0], |c| c.max_defense = value);
                Value::None
            }
            GET_RANGE => Value::Int(state_card(arena, ctx, &args[0]).map(|c| c.range).unwrap_or(0)),
            SET_RANGE => {
                let value = args[1].as_int();
                write_card(arena, ctx, &args[0], |c| c.range = value);
                Value::None
            }
            GET_DEFENSE => Value::Int(state_card(arena, ctx, &args[0]).map(|c| c.defense).unwrap_or(0)),
            GET_ATTACK => Value::Int(state_card(arena, ctx, &args[0]).map(|c| c.attack).unwrap_or(0)),
            SET_DEFENSE => {
                let value = args[1].as_int();
                write_card(arena, ctx, &args[0], |c| c.defense = value);
                Value::None
            }
            SET_ATTACK => {
                let value = args[1].as_int();
                write_card(arena, ctx, &args[0], |c| c.attack = value);
                Value::None
            }
            GET_KREDIT_BY_SIDE => Value::Int(ctx.state.player(side_of(args.get(1).map(|v| v.as_int()).unwrap_or(0))).kredits),
            SET_KREDIT_BY_SIDE => {
                ctx.state.player_mut(side_of(args.get(1).map(|v| v.as_int()).unwrap_or(0))).kredits = args.get(2).map(|v| v.as_int()).unwrap_or(0);
                Value::None
            }
            GET_KREDIT_SLOT_BY_SIDE => Value::Int(ctx.state.player(side_of(args.get(1).map(|v| v.as_int()).unwrap_or(0))).kredit_slots),
            SET_KREDIT_SLOT_BY_SIDE => {
                ctx.state.player_mut(side_of(args.get(1).map(|v| v.as_int()).unwrap_or(0))).kredit_slots = args.get(2).map(|v| v.as_int()).unwrap_or(0);
                Value::None
            }
            // host_prims_b.py:326 — the absolute cap is 24, not the per-turn growth of 12
            GET_MAX_POSSIBLE_KREDITS => Value::Int(24),
            // host_prims_b.py:331 — the HQ is a location card; its defense lives on the player state
            GET_HQ_DEFENSE => Value::Int(ctx.state.player(side_of(args.get(1).map(|v| v.as_int()).unwrap_or(0))).hq_defense),
            DAMAGE_HQ => {
                let side = side_of(args[0].as_int());
                let amount = args[1].as_int();
                let player = ctx.state.player_mut(side);
                player.hq_defense = (player.hq_defense - amount).max(0);
                Value::None
            }
            SUBTRACT_INT_INT => Value::Int(args[0].as_int() - args[1].as_int()),
            ARRAY_IS_NOT_EMPTY => match &args[0] {
                Value::List(id) => Value::Bool(!arena.list(*id).is_empty()),
                Value::None => Value::Bool(false),
                _ => Value::Bool(true),
            },
            ARRAY_CLEAR => {
                if std::env::var("KARDS_GOTCHA_TRACE").is_ok() {
                    if let Value::List(id) = &args[0] {
                        eprintln!(
                            "[clear] {} id={} len={}",
                            ctx.current_fn.unwrap_or("<none>"),
                            id,
                            arena.list(*id).len()
                        );
                    }
                }
                if let Value::List(id) = &args[0] {
                    if let Some(list) = arena.list_mut(*id) { list.clear(); }
                }
                Value::None
            }
            IS_INFANTRY => Value::Bool(kind_is(arena, ctx, &args[0], crate::carddb::CardType::Infantry)),
            IS_TANK => Value::Bool(kind_is(arena, ctx, &args[0], crate::carddb::CardType::Tank)),
            // EngineHost.cs:1217 — ground units are infantry, tanks and artillery
            IS_GROUND_UNIT => Value::Bool(matches!(
                card_kind(arena, ctx, &args[0]),
                Some(crate::carddb::CardType::Infantry) | Some(crate::carddb::CardType::Tank) | Some(crate::carddb::CardType::Artillery)
            )),
            IS_LOCATED_IN_DECK => Value::Bool(loc_of(arena, &args[0]) == 1),
            IS_LOCATED_IN_HAND => Value::Bool(loc_of(arena, &args[0]) == 2),
            IS_LOCATED_IN_DISCARD => Value::Bool(loc_of(arena, &args[0]) == 4),
            // WhichChooseOne (host_prims_a.py:865): the card's ChooseOne variable, falling back to the frame payload
            WHICH_CHOOSE_ONE => {
                if std::env::var("KARDS_CHOOSE_TRACE").is_ok() {
                    eprintln!("[choose] WhichChooseOne args={:?}", args);
                }
                let field = intern_well_known(ctx, "ChooseOne");
                match &args[0] {
                    Value::Obj(id) => match field {
                        Some(f) => {
                            let value = arena.get_var(*id, f).as_int();
                            if std::env::var("KARDS_CHOOSE_TRACE").is_ok() {
                                eprintln!("[choose] WhichChooseOne obj={} value={}", id, value);
                            }
                            Value::Int(value)
                        }
                        None => Value::Int(0),
                    },
                    other => {
                        if std::env::var("KARDS_CHOOSE_TRACE").is_ok() {
                            eprintln!("[choose] WhichChooseOne nonobj={:?}", other);
                        }
                        Value::Int(other.as_int())
                    }
                }
            }
            // host_prims_b.py:385-388 `IsSideActive`: static call, Python reads a[1] = side (a[0] is the receiver slot)
            IS_SIDE_ACTIVE => {
                let raw = args.get(1).map(|v| v.as_int()).unwrap_or(0);
                Value::Bool(matches!(raw, 1 | 2) && ctx.state.is_side_active(side_of(raw)))
            }
            GET_TURN_NUMBER => Value::Int(ctx.state.turn),
            NOT_EQUAL_BYTE_BYTE => {
                if std::env::var("KARDS_GOTCHA_TRACE").is_ok() {
                    eprintln!("[byte-ne] {:?} != {:?}", args[0], args[1]);
                }
                Value::Bool(args[0].as_int() != args[1].as_int())
            }
            // air units are fighters and bombers (CardType 3/4)
            IS_AIR_UNIT => Value::Bool(card_kind(arena, ctx, &args[0]).map(|k| matches!(k, crate::carddb::CardType::Fighter | crate::carddb::CardType::Bomber)).unwrap_or(false)),
            IS_SAME_SIDE_UNIT => {
                // BaseCardObject.IsSameSideUnit(side) receives the side enum, not another card.
                // Compare both ownership and unit type; orders share an owner but are not units.
                Value::Bool(state_card(arena, ctx, &args[0])
                    .is_some_and(|card| card.kind.is_unit() && card.owner as i32 == args.get(1).map(Value::as_int).unwrap_or(0)))
            }
            IS_WEATHER_CARD => Value::Bool(card_def(arena, ctx, &args[0]).map(|d| d.is_weather()).unwrap_or(false)),
            // host_prims_a.py `is_located_on_board`: an engine card on the support line (Board) or the frontline;
            // the host's synthetic HQ object is a location card on the board (`is_hq_obj -> true`). The HQ has no
            // engine zone entry, so it is recognised by its def id (or, for a pure host object, its name).
            IS_LOCATED_ON_BOARD => {
                if let Some(card) = state_card(arena, ctx, &args[0]) {
                    if card.def_id.starts_with("card_location_") {
                        return crate::vm::Prim::Done(Value::Bool(true));
                    }
                    return crate::vm::Prim::Done(Value::Bool(matches!(
                        card.loc,
                        crate::state::Loc::Board | crate::state::Loc::Frontline
                    )));
                }
                if let (Value::Obj(obj), Some(field)) = (&args[0], arena.name_field) {
                    let name = text_arg(arena, ctx, &arena.get_var(*obj, field));
                    if name.starts_with("card_location_") {
                        return crate::vm::Prim::Done(Value::Bool(true));
                    }
                }
                Value::Bool(false)
            }
            // --- T1: generic Kismet library ------------------------------------------------------------------
            // library.py:62 `NotEqual_StriStri`: case-insensitive string inequality over `str(a).lower()`; the host
            // coerces a null argument to "" first (host.py:21-28 `_null_defaults`, "Str" is in _STR).
            NOT_EQUAL_STRI_STRI => {
                let left = text_arg(arena, ctx, &args[0]);
                let right = text_arg(arena, ctx, &args[1]);
                if std::env::var("KARDS_GOTCHA_TRACE").is_ok()
                    && (right.eq_ignore_ascii_case("left") || right.eq_ignore_ascii_case("right"))
                {
                    eprintln!("[stri] {:?} != {:?}", left, right);
                }
                Value::Bool(left.to_lowercase() != right.to_lowercase())
            }
            // library.py:58 `EqualEqual_StrStr` / `EqualEqual_StriStri`
            EQUAL_EQUAL_STR_STR => Value::Bool(text_arg(arena, ctx, &args[0]) == text_arg(arena, ctx, &args[1])),
            EQUAL_EQUAL_STRI_STRI => Value::Bool(text_arg(arena, ctx, &args[0]).to_lowercase() == text_arg(arena, ctx, &args[1]).to_lowercase()),
            // library.py:61 `NotEqual_NameName`; names are interned by value, so equality is an id comparison
            NOT_EQUAL_NAME_NAME => Value::Bool(!python_eq(arena, ctx, &args[0], &args[1])),
            // library.py:65-69 conversions; a null argument coerces to 0 first (host.py:27, "Conv_" is in _NUM), so
            // `Conv_IntToString(None)` reads "0" rather than "None".
            CONV_INT_TO_STRING | CONV_INT_TO_TEXT | CONV_NAME_TO_STRING | CONV_TEXT_TO_STRING | CONV_STRING_TO_NAME => {
                conv_string(arena, ctx, &args[0])
            }
            CONV_INT_TO_BOOL => Value::Bool(args[0].as_int() != 0),
            CONV_BYTE_TO_INT => Value::Int(args[0].as_int()),
            CONV_INT_TO_DOUBLE => Value::Float(args[0].as_int() as f32),
            CONV_INT_TO_INT64 => Value::Int(args[0].as_int()),
            // library.py:67 `Conv_StringToInt`: int(s) when s strips to digits (with an optional leading minus), else 0
            CONV_STRING_TO_INT => Value::Int(parse_python_int(&text_arg(arena, ctx, &args[0]))),
            // library.py:69 `Concat_StrStr`: str(a) + str(b), null arguments read as "" (host.py:27 "Concat" is in _STR)
            CONCAT_STR_STR => {
                let mut text = text_arg(arena, ctx, &args[0]);
                text.push_str(&text_arg(arena, ctx, &args[1]));
                dynamic_text(arena, ctx, &text)
            }
            // library.py:42 `PrintString` is a no-op in the headless host
            PRINT_STRING => Value::None,
            // library.py:49-53 arithmetic / boolean helpers
            MULTIPLY_INT_INT => Value::Int(args[0].as_int().wrapping_mul(args[1].as_int())),
            DIVIDE_INT_INT => {
                // library.py:18-19 `_trunc_div`: int(a / b), 0 when b is 0
                let b = args[1].as_int();
                Value::Int(if b == 0 { 0 } else { args[0].as_int() / b })
            }
            PERCENT_INT_INT => {
                // library.py:50: int(FMath::Fmod(a, b)), 0 when b is 0
                let b = args[1].as_int();
                Value::Int(if b == 0 { 0 } else { args[0].as_int() % b })
            }
            ABS_INT => Value::Int(args[0].as_int().wrapping_abs()),
            MAX | MIN => numeric_extreme(args, id == MAX),
            CLAMP => {
                // library.py:52: max(lo, min(hi, v))
                let v = args[0].as_int();
                let lo = args[1].as_int();
                let hi = args[2].as_int();
                Value::Int(lo.max(v.min(hi)))
            }
            // library.py:69 `Len`: len(str / list); a null reads as "" first (host.py:27 "Len" is in _STR)
            LEN => Value::Int(python_len(arena, ctx, &args[0])),
            // library.py:33 `IsEmpty` = `not value` (Python truthiness)
            IS_EMPTY | TEXT_IS_EMPTY => Value::Bool(!truthy(arena, ctx, &args[0])),
            // library.py:72 `SelectInt` / `SelectString`: `a if pick else b`
            SELECT_INT | SELECT_STRING => {
                if truthy(arena, ctx, &args[2]) {
                    args[0].clone()
                } else {
                    args[1].clone()
                }
            }
            // library.py:40 `GetTheOtherSide`: {1:2, 2:1}.get(side, 0)
            GET_THE_OTHER_SIDE => Value::Int(match args[0].as_int() {
                1 => 2,
                2 => 1,
                _ => 0,
            }),
            // library.py:43-45 `Conv_JsonValueTo*`: a value of another kind reads as the type's zero value
            CONV_JSON_VALUE_TO_INTEGER => Value::Int(match &args[0] {
                Value::Int(v) => *v,
                Value::Bool(v) => *v as i32,
                Value::Float(v) => *v as i32,
                Value::Str(s) => parse_python_int(&text_of(arena, ctx, *s)),
                _ => 0,
            }),
            CONV_JSON_VALUE_TO_BOOL => Value::Bool(python_json_bool(arena, ctx, &args[0])),
            CONV_JSON_VALUE_TO_STRING => dynamic_text(arena, ctx, &value_text(arena, ctx, &args[0])),
            // library.py:55 `EqualEqual_BoolBool` / `NotEqual_BoolBool` / `BooleanNOR`
            EQUAL_EQUAL_BOOL_BOOL => Value::Bool(truthy(arena, ctx, &args[0]) == truthy(arena, ctx, &args[1])),
            BOOLEAN_NOR => Value::Bool(!(truthy(arena, ctx, &args[0]) || truthy(arena, ctx, &args[1]))),
            // library.py:56 `EqualEqual_DoubleDouble`
            EQUAL_EQUAL_DOUBLE_DOUBLE => Value::Bool(python_eq(arena, ctx, &args[0], &args[1])),
            // library.py:46 `EnumCompare*`: the enums are integers, `a == b`; `host.py` math also writes the branch index
            // to the out pin (`outs[0](0 if result else 1)`), which the `DoneMulti` preamble above provides.
            // library.py:37 `IsGameplayTagValid`: a tag is valid when its serialized name is non-empty; a struct value is
            // the two-tuple ('GameplayTag', [name]) (the host simplifies FGameplayTag::IsValid the same way)
            IS_GAMEPLAY_TAG_VALID => Value::Bool(match &args[0] {
                Value::List(id) => {
                    let items = arena.list(*id);
                    if items.len() == 2 {
                        match &items[1] {
                            Value::List(names) => arena.list(*names).first().map(|v| truthy(arena, ctx, v)).unwrap_or(false),
                            other => truthy(arena, ctx, other),
                        }
                    } else {
                        !items.is_empty()
                    }
                }
                other => truthy(arena, ctx, other),
            }),
            // library.py:71 `MakeLiteral*`: identity
            MAKE_LITERAL_INT | MAKE_LITERAL_BYTE | MAKE_LITERAL_TEXT => args[0].clone(),
            // host_prims_a.py:440 `GetEnumeratorUserFriendlyName`: `str(a[1])` in the Python host, i.e. the string form
            // of the enum object the call passes (the C# host does the same `_str(a[1])`; a[0] is the receiver slot and
            // is null for the math-kind call the blueprint emits, host.py:187-190 `[None, *args]`)
            GET_ENUMERATOR_USER_FRIENDLY_NAME => {
                // `GetEnumeratorUserFriendlyName(<EnumClass>, value)`: UE answers the enumerator's friendly name (the
                // display name without the `E` prefix). The Python reference implements this as `str(value)`, which is
                // enough there because its action pipeline never reaches the call sites that need the name, but the
                // blueprint-side end-of-turn sub-action does need `ESideEnum -> Left/Right` for
                // `BP_OnlineMatch.ReceiveActionEndTurn` to parse the side (`SideStringToEnum` compares against
                // "left"/"right"). Keep the numeric fallback for every other enum.
                let enum_name = args
                    .iter()
                    .find_map(|value| match value {
                        Value::Obj(_) => Some(value_text(arena, ctx, value).to_lowercase()),
                        _ => None,
                    })
                    .unwrap_or_default();
                let raw = args.iter().rev().find_map(|value| match value {
                    Value::Int(number) => Some(*number),
                    Value::Float(number) => Some(*number as i32),
                    _ => None,
                });
                let text = match raw {
                    Some(value) if enum_name.contains("esideenum") => match value {
                        0 => "None".to_string(),
                        1 => "Left".to_string(),
                        2 => "Right".to_string(),
                        other => other.to_string(),
                    },
                    Some(value) if enum_name.contains("ecardlocationenum") => match value {
                        5 => "board_hqleft".to_string(),
                        6 => "board_hqright".to_string(),
                        7 => "board_frontline".to_string(),
                        other => other.to_string(),
                    },
                    Some(value) => value.to_string(),
                    // Unreal zero-initializes enum locals. ChangeBuffsFromCards uses the default
                    // EChangeType (tempBuffGive = 0) to find the temporary modifier it removes.
                    None if enum_name.contains("echangetype") => "0".to_string(),
                    None => match args.get(1) {
                        Some(Value::None) | None => String::new(),
                        Some(v) => value_text(arena, ctx, v),
                    },
                };
                if std::env::var("KARDS_GOTCHA_TRACE").is_ok() {
                    eprintln!("[enum-name] args={:?} -> {:?}", args, text);
                }
                dynamic_text(arena, ctx, &text)
            }
            // --- T1: container library (library.py:156-199 NATIVES, applied to the IR's list values) -------------
            // library.py:163 `Array_Contains`: `item in array`; a null container reads as empty
            ARRAY_CONTAINS => Value::Bool(array_find(arena, ctx, &args[0], &args[1]) >= 0),
            // library.py:164 `Array_Find`: index or -1
            ARRAY_FIND => Value::Int(array_find(arena, ctx, &args[0], &args[1])),
            // library.py:184 `Array_LastIndex`: len(array or []) - 1
            ARRAY_LAST_INDEX => Value::Int(match &args[0] {
                Value::List(id) => arena.list(*id).len() as i32 - 1,
                _ => -1,
            }),
            // library.py:166 `Array_Remove`: delete the item at a valid index (out-of-range is a warning, not an error)
            ARRAY_REMOVE => {
                if let Value::List(id) = &args[0] {
                    let index = args[1].as_int();
                    let Some(list) = arena.list_mut(*id) else { return crate::vm::Prim::Done(Value::None) };
                    if index >= 0 && (index as usize) < list.len() {
                        list.remove(index as usize);
                    }
                }
                Value::None
            }
            // library.py:89-93 `Array_AddUnique`: append when missing and return the new index, else -1
            ARRAY_ADD_UNIQUE => {
                if let Value::List(id) = &args[0] {
                    if array_find(arena, ctx, &args[0], &args[1]) < 0 {
                        let list = arena.list_mut(*id).expect("valid list id");
                        list.push(args[1].clone());
                        Value::Int(list.len() as i32 - 1)
                    } else {
                        Value::Int(-1)
                    }
                } else {
                    Value::Int(-1)
                }
            }
            // library.py:96-100 `Array_RemoveItem`: remove the first equal element, report whether one was removed
            ARRAY_REMOVE_ITEM => {
                let mut removed = false;
                if let Value::List(id) = &args[0] {
                    let index = array_find(arena, ctx, &args[0], &args[1]);
                    if index >= 0 {
                        if let Some(list) = arena.list_mut(*id) { list.remove(index as usize); }
                        removed = true;
                    }
                }
                Value::Bool(removed)
            }
            // library.py:191 `Array_IsValidIndex`: 0 <= index < len(array or [])
            ARRAY_IS_VALID_INDEX => {
                let index = args[1].as_int();
                let length = match &args[0] {
                    Value::List(id) => arena.list(*id).len(),
                    _ => 0,
                };
                Value::Bool(index >= 0 && (index as usize) < length)
            }
            // library.py:167 `Array_Append`: extend with another array (a null container reads as empty and writes are lost)
            ARRAY_APPEND => {
                if std::env::var("KARDS_GOTCHA_TRACE").is_ok() {
                    let dest_len = match &args[0] { Value::List(id) => arena.list(*id).len(), _ => usize::MAX };
                    let src_len = match &args[1] { Value::List(id) => arena.list(*id).len(), _ => usize::MAX };
                    eprintln!(
                        "[append] {} dest={:?} dest_len={} src={:?} src_len={}",
                        ctx.current_fn.unwrap_or("<none>"),
                        args[0],
                        dest_len,
                        args[1],
                        src_len
                    );
                }
                if let (Value::List(dst), Value::List(src)) = (&args[0], &args[1]) {
                    let items = arena.list(*src).to_vec();
                    if let Some(list) = arena.list_mut(*dst) { list.extend(items); }
                }
                Value::None
            }
            // library.py:108-119 `Array_Insert`: a real index (not a bool) in 0..=len inserts, anything else is a warning
            ARRAY_INSERT => {
                if let (Value::List(id), Value::Int(index)) = (&args[0], &args[2]) {
                    let Some(list) = arena.list_mut(*id) else { return crate::vm::Prim::Done(Value::None) };
                    if *index >= 0 && (*index as usize) <= list.len() {
                        list.insert(*index as usize, args[1].clone());
                    }
                }
                Value::None
            }
            // library.py:170 `Array_Set`: set a valid index (the Python host raises on an invalid one; leaving the array
            // untouched is the safe equivalent of the C# host's out-of-range warning)
            ARRAY_SET => {
                if let Value::List(id) = &args[0] {
                    let index = args[1].as_int();
                    let Some(list) = arena.list_mut(*id) else { return crate::vm::Prim::Done(Value::None) };
                    if index >= 0 && (index as usize) < list.len() {
                        list[index as usize] = args[2].clone();
                    }
                }
                Value::None
            }
            // library.py:193-194 `Array_Reverse` / `Array_Identical`
            ARRAY_REVERSE => {
                if let Value::List(id) = &args[0] {
                    if let Some(list) = arena.list_mut(*id) { list.reverse(); }
                }
                Value::None
            }
            ARRAY_IDENTICAL => Value::Bool(python_eq(arena, ctx, &args[0], &args[1])),
            // library.py:197 `Array_Resize`: (array + [None; n])[:max(0, n)]
            ARRAY_RESIZE => {
                let length = args[1].as_int().max(0) as usize;
                if let Value::List(id) = args[0] {
                    let Some(items) = arena.list_mut(id) else { return crate::vm::Prim::Done(Value::None) };
                    items.truncate(length);
                    items.resize(length, Value::None);
                }
                Value::None
            }
            // --- P0: remaining string / text / numeric conversions ---------------------------------------------
            // host_prims_a.py:259-261 `getTotalAttack`, Card.cs:76 / core.py:981-982: max(0, attack + buff_attack)
            GET_TOTAL_ATTACK => Value::Int(
                state_card(arena, ctx, &args[0])
                    .map(|c| (c.attack + c.buff_attack).max(0))
                    .unwrap_or(0),
            ),
            // KismetMathLibrary.h:3644 Conv_BoolToInt: InBool ? 1 : 0 (the Python host has no entry for it)
            CONV_BOOL_TO_INT => Value::Int(if args[0].as_bool() { 1 } else { 0 }),
            // KismetMathLibrary.h:3600 Conv_IntToByte: InInt & 255
            CONV_INT_TO_BYTE => Value::Int(args[0].as_int() & 255),
            // KismetMathLibrary.h:3604 Conv_Int64ToInt: int (the IR only holds i32 integers)
            CONV_INT64_TO_INT => Value::Int(args[0].as_int()),
            // KismetStringLibrary / KismetTextLibrary: strings and texts share the host's value representation
            CONV_STRING_TO_TEXT => args[0].clone(),
            // KismetStringLibrary.h:314 NotEqual_StrStr: case-sensitive inequality. The Python host lacks this table
            // entry, so its calls fall to `_miss`; the game's own semantics are used instead (documented divergence).
            NOT_EQUAL_STR_STR => Value::Bool(text_arg(arena, ctx, &args[0]) != text_arg(arena, ctx, &args[1])),
            // KismetTextLibrary.h:215 EqualEqual_TextText: `a == b`
            EQUAL_EQUAL_TEXT_TEXT => Value::Bool(text_arg(arena, ctx, &args[0]) == text_arg(arena, ctx, &args[1])),
            // KismetStringLibrary IsEmpty / KismetTextLibrary TextIsEmpty
            STRING_IS_EMPTY => Value::Bool(text_arg(arena, ctx, &args[0]).is_empty()),
            // KismetStringLibrary.h:424 ToLower
            TO_LOWER => dynamic_text(arena, ctx, &text_arg(arena, ctx, &args[0]).to_lowercase()),
            // KismetMathLibrary.h:822 FMod (the Python entry `_m.fmod` returns the remainder as a float)
            F_MOD => Value::Float(as_float(&args[0]) as f32 % as_float(&args[1]) as f32),
            // KismetMathLibrary.h:798 FTrunc: `int(a)` (library.py:51 'FTrunc')
            F_TRUNC => Value::Int(as_float(&args[0]) as i32),
            // KismetStringLibrary.h:551-559 LeftChop / RightChop remove characters from either end
            LEFT_CHOP => {
                let text = text_arg(arena, ctx, &args[0]);
                let count = args[1].as_int().max(0) as usize;
                let kept = text.chars().count().saturating_sub(count);
                dynamic_text(arena, ctx, &text.chars().take(kept).collect::<String>())
            }
            RIGHT_CHOP => {
                let text = text_arg(arena, ctx, &args[0]);
                let count = args[1].as_int().max(0) as usize;
                dynamic_text(arena, ctx, &text.chars().skip(count).collect::<String>())
            }
            // KismetStringLibrary Conv_DoubleToString: Python-style float text
            CONV_DOUBLE_TO_STRING => dynamic_text(arena, ctx, &format_python_float(as_float(&args[0]) as f32)),
            // --- P0: map / set leaf operations ------------------------------------------------------------------
            // The IR has no dict/set value type yet (see the module docs on value.rs); a container that exists is a
            // list of [key, value] pair lists, and a null container reads as an empty one (library.py:202-204
            // `_tolerant`: "a null container reads as empty (a write to it is lost), as a null array does in Kismet").
            // That is also what the Python host sees for an uninitialised map ivar until its `H.iv` lazily creates the
            // declared container, so the empty-container answer is the same one the reference gives before the map is
            // populated.
            // library.py:190 `Map_Find` returns `(key in map, map[key])`: the bool is the return value and the value goes
            // to the out parameter (`Prim::DoneMulti([Bool(found), value])`; Python `_apply` puts vals[1:] into the outs).
            MAP_FIND => {
                let found = map_entry_index(arena, ctx, &args[0], &args[1]);
                let value = match found {
                    Some(index) => map_pair(arena, &args[0], index).map(|pair| pair.1).unwrap_or(Value::None),
                    None => Value::None,
                };
                if std::env::var("KARDS_MAP_TRACE").is_ok() {
                    eprintln!("[map.find] key={} found={:?} value={:?}", value_text(arena, ctx, &args[1]), found, value);
                }
                return crate::vm::Prim::DoneMulti(vec![Value::Bool(found.is_some()), value]);
            }
            MAP_CLEAR => {
                if let Value::List(id) = &args[0] {
                    if let Some(list) = arena.list_mut(*id) { list.clear(); }
                }
                Value::None
            }
            MAP_ADD => {
                if std::env::var("KARDS_MAP_TRACE").is_ok() {
                    let (list_id, len) = match &args[0] {
                        Value::List(id) => (Some(*id), arena.list(*id).len()),
                        _ => (None, 0),
                    };
                    eprintln!(
                        "[map.add]  map={:?} len={} key={:?} value={:?}",
                        list_id, len, args.get(1), args.get(2)
                    );
                }
                map_add(arena, ctx, &args[0], &args[1], &args[2]);
                Value::None
            }
            MAP_KEYS | MAP_VALUES => {
                let take_key = id == MAP_KEYS;
                let mut out = Vec::new();
                if let Value::List(list_id) = &args[0] {
                    for index in 0..arena.list(*list_id).len() {
                        if let Some(pair) = map_pair(arena, &args[0], index) {
                            out.push(if take_key { pair.0 } else { pair.1 });
                        }
                    }
                }
                Value::List(arena.alloc_list(out))
            }
            MAP_IS_NOT_EMPTY => Value::Bool(!map_is_empty(arena, &args[0])),
            MAP_IS_EMPTY => Value::Bool(map_is_empty(arena, &args[0])),
            MAP_CONTAINS => Value::Bool(map_entry_index(arena, ctx, &args[0], &args[1]).is_some()),
            MAP_LENGTH => Value::Int(map_length(arena, &args[0])),
            // library.py:182: `a[0].pop(a[1], None) is not None` - False both for a missing key and for a stored None
            MAP_REMOVE => {
                let mut removed = false;
                if let Value::List(id) = &args[0] {
                    if let Some(index) = map_entry_index(arena, ctx, &args[0], &args[1]) {
                        let old = map_pair(arena, &args[0], index).map(|pair| pair.1).unwrap_or(Value::None);
                        if let Some(list) = arena.list_mut(*id) { list.remove(index); }
                        removed = !matches!(old, Value::None);
                    }
                }
                Value::Bool(removed)
            }
            // Set_* (library.py:171-187): the IR models a set as a list (EX_SetSet is emitted as MKARR); membership
            // uses Python equality and the operations keep the list distinct.
            SET_CONTAINS => Value::Bool(array_find(arena, ctx, &args[0], &args[1]) >= 0),
            SET_CLEAR => {
                if let Value::List(id) = &args[0] {
                    if let Some(list) = arena.list_mut(*id) { list.clear(); }
                }
                Value::None
            }
            // library.py:187 Set_ToArray: `(None, list(a[0] or ()))` - the out slot receives a copy
            SET_TO_ARRAY => {
                let items = match &args[0] {
                    Value::List(id) => arena.list(*id).to_vec(),
                    _ => Vec::new(),
                };
                if std::env::var("KARDS_MAP_TRACE").is_ok() {
                    eprintln!("[set.to_array] in={:?} len={}", args.get(0), items.len());
                }
                Value::List(arena.alloc_list(items))
            }
            // library.py:171 Set_Add: append when missing (a null set write is lost, like the other tolerant containers)
            SET_ADD => {
                if let Value::List(id) = &args[0] {
                    if array_find(arena, ctx, &args[0], &args[1]) < 0 {
                        if let Some(list) = arena.list_mut(*id) { list.push(args[1].clone()); }
                    }
                }
                Value::None
            }
            // library.py:175 Set_Remove returns whether the item was present (then discards it)
            SET_REMOVE => {
                let mut present = false;
                if let Value::List(id) = &args[0] {
                    let index = array_find(arena, ctx, &args[0], &args[1]);
                    if index >= 0 {
                        if let Some(list) = arena.list_mut(*id) { list.remove(index as usize); }
                        present = true;
                    }
                }
                Value::Bool(present)
            }
            SET_LENGTH => Value::Int(match &args[0] {
                Value::List(id) => arena.list(*id).len() as i32,
                _ => 0,
            }),
            SET_IS_NOT_EMPTY => Value::Bool(match &args[0] {
                Value::List(id) => !arena.list(*id).is_empty(),
                _ => false,
            }),
            // --- T2: card-bound helpers (host_prims_a.py / host_prims_b.py) ------------------------------------
            // library.py:198 `DirectClientLogger` is an explicit no-op in the Python host (and there is no client here)
            DIRECT_CLIENT_LOGGER => Value::None,
            // host_prims_a.py:219-226 `IsUnrevealedCovertCard`: the engine's covert flag. The Rust card state keeps the
            // keyword bitfield (core.py:115 Covert = 1<<11) rather than the separate `covert` field, so that bit is used.
            IS_UNREVEALED_COVERT_CARD => Value::Bool(card_keyword(arena, ctx, &args[0], crate::state::kw::COVERT)),
            // `HasCustomAbility` also sees abilities granted through CustomAbilityAdd; TriggerDestruction
            // uses this predicate to decide whether to traverse the received-ability ledger.
            HAS_CUSTOM_ABILITY => {
                let ability = text_arg(arena, ctx, &args[1]);
                Value::Bool(has_custom_ability_from_card(arena, ctx, &args[0], &ability, None))
            }
            // host_prims_a.py:173-176 `IsVeteran`: the engine flag or the client-written mirror `j_veteran`
            IS_VETERAN => Value::Bool(
                state_card(arena, ctx, &args[0]).map(|c| c.veteran).unwrap_or(false)
                    || truthy(arena, ctx, &mirror_field_value(arena, ctx, &args[0], "j_veteran")),
            ),
            // host_prims_a.py:391-414 `HasCustomAbilityFromCard` checks the giver ledger before card-local text.
            HAS_CUSTOM_ABILITY_FROM_CARD => {
                let ability = text_arg(arena, ctx, &args[1]);
                Value::Bool(has_custom_ability_from_card(arena, ctx, &args[0], &ability, args.get(2)))
            }
            // host_prims_a.py:235-240 `getHasGameplayTag` = host_prims_b.py:638-674 `TagMatch` (the def-tag tail needs
            // the card table, which the VM host does not hand to primitives yet)
            BAKER_STREET_CANDIDATES => {
                let orders = args[1].as_bool();
                let candidates = match args[0] {
                    Value::List(id) => arena
                        .list(id)
                        .iter()
                        .filter(|card| {
                            let Some(def) = card_def(arena, ctx, card) else { return false };
                            def.faction == "Britain"
                                && if orders {
                                    def.is_order()
                                } else {
                                    matches!(
                                        def.id.as_str(),
                                        "card_unit_7th_scottish_borderers"
                                            | "card_unit_ox_and_bucks"
                                            | "card_unit_5th_parachute_brigade"
                                            | "card_unit_1st_airborne"
                                            | "card_unit_6th_airlanding_brigade"
                                            | "card_unit_10th_para_battalion"
                                    ) || tag_match(arena, ctx, card, "subtype.commando")
                                }
                        })
                        .cloned()
                        .collect(),
                    _ => Vec::new(),
                };
                Value::List(arena.alloc_list(candidates))
            }
            GET_HAS_GAMEPLAY_TAG => {
                let tag = tag_text_of(arena, ctx, &args[1]);
                let found = tag_match(arena, ctx, &args[0], &tag);
                if std::env::var_os("KARDS_SELECTION_TRACE").is_some() {
                    eprintln!("[tag] card={:?} tag={tag:?} found={found}", state_card(arena, ctx, &args[0]).map(|c| c.id));
                }
                Value::Bool(found)
            }
            // host_prims_a.py:447-491: the Has* family reads engine keyword bits
            GET_HAS_FURY => Value::Bool(card_keyword(arena, ctx, &args[0], crate::state::kw::FURY)),
            GET_HAS_GUARD => Value::Bool(card_keyword(arena, ctx, &args[0], crate::state::kw::GUARD)),
            GET_HAS_BLITZ => Value::Bool(card_keyword(arena, ctx, &args[0], crate::state::kw::BLITZ)),
            GET_HAS_SMOKESCREEN => Value::Bool(card_keyword(arena, ctx, &args[0], crate::state::kw::SMOKESCREEN)),
            GET_HAS_AMBUSH => Value::Bool(card_keyword(arena, ctx, &args[0], crate::state::kw::AMBUSH)),
            GET_HAS_SHOCK => {
                let value = card_keyword(arena, ctx, &args[0], crate::state::kw::SHOCK);
                if std::env::var_os("KARDS_KEYWORD_TRACE").is_some() {
                    eprintln!("[shock-check] card={:?} result={} caller={:?}", card_id_of(arena, &args[0]), value, ctx.current_fn);
                }
                Value::Bool(value)
            },
            GET_HAS_IMMUNE => Value::Bool(card_keyword(arena, ctx, &args[0], crate::state::kw::IMMUNE)),
            HAS_ACTIVE_PINCER_EFFECT => Value::Bool(card_keyword(arena, ctx, &args[0], crate::state::kw::PINCER)),
            GET_HAS_MOBILIZE => Value::Bool(card_keyword(arena, ctx, &args[0], crate::state::kw::MOBILIZE)),
            // host_prims_a.py:282-285 `HasBond`; :1276 `HasCampaignUpgrade` is not ported
            HAS_BOND => Value::Bool(card_keyword(arena, ctx, &args[0], crate::state::kw::BOND)),
            // host_prims_a.py:229-231 `getHasAlpine`: the client writes the flag into the mirror as `hasAlpine`
            GET_HAS_ALPINE => Value::Bool(truthy(arena, ctx, &mirror_field_value(arena, ctx, &args[0], "hasAlpine"))),
            // host_prims_a.py:278-279 `IsExile`: not modelled by the engine, always false
            IS_EXILE => Value::Bool(false),
            // host_prims_a.py:354-373: the "cannot attack / be attacked" family is an ability-token containment
            HAS_CANT_ATTACK => Value::Bool(has_ability_token(arena, ctx, &args[0], "cantAttack")),
            HAS_CANT_ATTACK_TYPE => {
                let kind = text_arg(arena, ctx, &args[1]);
                Value::Bool(has_ability_token(arena, ctx, &args[0], &format!("cantAttack{}", kind)))
            }
            HAS_CANT_BE_ATTACKED_BY => {
                let kind = text_arg(arena, ctx, &args[1]);
                Value::Bool(has_ability_token(arena, ctx, &args[0], &format!("cantBeAttackedBy{}", kind)))
            }
            // host_prims_a.py:877-879 `getAndDecryptKredit`: `c.kredit_cost` (the plaintext cost).
            // Static card-pool objects have no live CardState; their class-default cost is still readable through CardDb.
            GET_AND_DECRYPT_KREDIT => Value::Int(
                state_card(arena, ctx, &args[0]).map(|c| c.kredit_cost)
                    .or_else(|| card_def(arena, ctx, &args[0]).map(|def| def.kredits))
                    .unwrap_or(0),
            ),
            // host_prims_a.py:612-615 `getTotalKreditCost`: max(0, kredit_cost)
            GET_TOTAL_KREDIT_COST => {
                // Static pool objects have definitions but no live CardState; Python resolves those
                // as detached cards with their class-default cost.
                Value::Int(state_card(arena, ctx, &args[0]).map(|c| ctx.state.play_cost(c))
                    .or_else(|| card_def(arena, ctx, &args[0]).map(|d| d.kredits))
                    .unwrap_or(0).max(0))
            }
            // host_prims_a.py:253-255 `getAndDecryptAttack`: the engine attack, falling back to the mirror's `attack`
            GET_AND_DECRYPT_ATTACK => Value::Int(match state_card(arena, ctx, &args[0]) {
                Some(card) => card.attack,
                None => mirror_int(arena, ctx, &args[0], "attack"),
            }),
            // host.py:37 `_ATTACK_ENCRYPTION`: `IsForecastCard` is always false (the C# host does the same)
            IS_FORECAST_CARD => Value::Bool(false),
            // host_prims_a.py:545-562 `setAndEncryptDefense`: the headless sim writes plaintext; damage clamps at 0 and
            // a heal raises max_defense to the new value. (The Python host's HQ branch goes through the engine HQ value;
            // an HQ object is not resolvable from a primitive here, so HQ damage keeps flowing through DamageHQ.)
            SET_AND_ENCRYPT_DEFENSE => {
                let value = args[1].as_int().max(0);
                // host_prims_a.py:545-562: the HQ is an integer in the engine. When the target is the HQ location card,
                // the write goes to PlayerState.hq (a damage may end the match) instead of a normal card defense, so
                // blueprint damage (DamageMultipleCards / setAndEncryptDefense) reaches the HQ the reference way.
                // The blueprints address the HQ as a host object (UBaseCardObject_HQ, marked with isHq), not as an
                // engine card; hq_side_of mirrors host_base.py::hq_side_of for that representation.
                let hq_obj = match &args[0] {
                    Value::Obj(obj) => hq_side_of(arena, ctx, *obj),
                    _ => None,
                };
                if let Some(side) = hq_obj {
                    {
                        let player = ctx.state.player_mut(side);
                        player.hq_defense = value;
                    }
                    if value <= 0 {
                        ctx.state.done = true;
                        ctx.state.winner = side.opposite();
                    }
                    if let Value::Obj(obj) = &args[0] {
                        if let Some(field) = ctx.strings.iter().position(|name| name.eq_ignore_ascii_case("defense")) {
                            arena.set_var(*obj, field as crate::value::StrId, Value::Int(value));
                        }
                    }
                    return crate::vm::Prim::Done(Value::None);
                }
                let hq = state_card(arena, ctx, &args[0]).filter(|card| card.def_id.starts_with("card_location_")).map(|card| (card.id, card.owner));
                if let Some((card_id, side)) = hq {
                    {
                        let player = ctx.state.player_mut(side);
                        player.hq_defense = value;
                    }
                    if value <= 0 {
                        ctx.state.done = true;
                        ctx.state.winner = side.opposite();
                    }
                    if let Some(card) = ctx.state.card_mut(card_id) {
                        card.defense = value;
                        card.max_defense = card.max_defense.max(value);
                    }
                    if let Some(mirror) = arena.card_objs.get(&card_id).copied() {
                        if let Some(field) = arena.defense_field {
                            arena.set_var(mirror, field, Value::Int(value));
                        }
                    }
                } else {
                    write_card(arena, ctx, &args[0], |card| {
                        card.defense = value;
                        card.max_defense = card.max_defense.max(value);
                    });
                }
                Value::None
            }
            // host_prims_a.py:538-540 `getAndDecryptDefense`: the engine defense, falling back to the mirror's `defense`
            GET_AND_DECRYPT_DEFENSE => Value::Int(match state_card(arena, ctx, &args[0]) {
                Some(card) => card.defense,
                None => mirror_int(arena, ctx, &args[0], "defense"),
            }),
            // host_prims_a.py:590-594 `setAndEncryptKredit`: kredit_cost = max(0, value)
            SET_AND_ENCRYPT_KREDIT => {
                let value = args[1].as_int().max(0);
                write_card(arena, ctx, &args[0], |card| card.kredit_cost = value);
                Value::None
            }
            // host_prims_a.py:265-267 `getTotalHeavyArmor`: the engine value, falling back to the mirror's `heavyArmor`
            GET_TOTAL_HEAVY_ARMOR => Value::Int(match state_card(arena, ctx, &args[0]) {
                Some(card) => card.heavy_armor,
                None => mirror_int(arena, ctx, &args[0], "heavyArmor"),
            }),
            // host_prims_a.py:808-816 `CustomName1Add` / `CustomName1Remove`: host_prims_b.py:568-591 suffix
            // add/remove, idempotent (a tag already present is not appended twice)
            CUSTOM_NAME1_ADD => {
                let tag = text_arg(arena, ctx, &args[1]);
                suffix_add(arena, ctx, &args[0], "customName1", &tag);
                Value::None
            }
            CUSTOM_NAME1_REMOVE => {
                let tag = text_arg(arena, ctx, &args[1]);
                suffix_remove(arena, ctx, &args[0], "customName1", &tag);
                Value::None
            }
            // host_prims_a.py:419-426 `CustomName2Add`: no idempotency check, an empty current value takes the tag alone
            CUSTOM_NAME2_ADD => {
                let tag = text_arg(arena, ctx, &args[1]);
                let current = mirror_text(arena, ctx, &args[0], "customName2");
                let text = if current.is_empty() { tag } else { format!("{},{}", current, tag) };
                set_mirror_text(arena, ctx, &args[0], "customName2", &text);
                Value::None
            }
            CUSTOM_NAME2_REMOVE => {
                let tag = text_arg(arena, ctx, &args[1]);
                suffix_remove(arena, ctx, &args[0], "customName2", &tag);
                Value::None
            }
            // Lead instruction: the Python reference has no implementation for IsReconnectMatch either (no FnIndex
            // definition; in lenient mode `_miss` records the call and answers null, see host_base.py `_miss` and
            // session.py:189 `self.host.lenient = True`). This is NOT a real semantic, only parity with the reference:
            // a replay is never a reconnect, so the blueprint's reconnect-only branch stays on the else path.
            IS_RECONNECT_MATCH => Value::Bool(false),
            // library.py:57 `EqualEqual_ObjectObject` / :62 `NotEqual_ObjectObject`: Python `a is b` / `a is not b`.
            // Blueprint objects are KObjs; two mirrors of different cards are different objects, so the arena object id
            // is the identity. Lists are objects too; primitive values compare by value (the CPython small-int cache is
            // what makes `a is b` true for equal small ints, which is the closest faithful reading).
            EQUAL_EQUAL_OBJECT_OBJECT => Value::Bool(python_identity(arena, &args[0], &args[1])),
            NOT_EQUAL_OBJECT_OBJECT => Value::Bool(!python_identity(arena, &args[0], &args[1])),
            // --- T2 batch 5: cheap leaf natives surfaced by the receiver-aware emitter --------------------------
            // library.py:39 `Format`: `lambda fmt, *_: fmt` - the headless host returns the format string unchanged
            FORMAT => args[0].clone(),
            // `ParseIntoArray` (KismetStringLibrary: SourceString, Delimiter, CullEmpty, out array) has no Python
            // implementation: the lenient host records a missing native and leaves the out parameter at its declared
            // default (an empty array, H.locals `$array`). The empty array is the faithful observable behaviour; a
            // real implementation needs the currently missing host hook.
            PARSE_INTO_ARRAY => {
                let list = arena.alloc_list(Vec::new());
                Value::List(list)
            }
            // host_prims_a.py:661-664 `SetStaticCampaignName`: pure metadata, registered as a no-op in the reference
            SET_STATIC_CAMPAIGN_NAME => Value::None,
            // host_prims_a.py:656-658 `GetStaticCampaignName`: ret and out are both "" in the reference host
            GET_STATIC_CAMPAIGN_NAME => dynamic_text(arena, ctx, ""),
            // host_prims_a.py:640-641 / :650-652 / :692-694: campaign/crypto bookkeeping with no simulation effect
            INITIALIZE_ENCRYPTION => Value::None,
            INIT_STATIC_GAMEPLAY_TAGS => Value::None,
            SET_OBJECTIVE_COUNTER => Value::None,
            NOTIFER_STAR_COUNTER_CHANGED => Value::None,
            ON_CREATE_CARD => Value::None,
            // host_prims_a.py:1657-1662 `CopyData`: only used by ConstructAndCopyCard for presentation actors
            COPY_DATA => Value::None,
            // host_prims_a.py:645-647 `GetEncryptionKey`: ret and out are both "" in the reference host
            GET_ENCRYPTION_KEY => dynamic_text(arena, ctx, ""),
            // host_prims_a.py:678-681 `IsEditor`: a headless match is never the editor
            IS_EDITOR => Value::Bool(false),
            // host_prims_c.py:107 `IsOwnedByClientSide`: the receiver card's owner equals the client side, which the
            // Python host takes from `logic.vars['mySide']` defaulting to the engine's current side. Primitives cannot
            // read the logic singleton, so the engine's current side is used (the reference's default).
            IS_OWNED_BY_CLIENT_SIDE => Value::Bool(
                state_card(arena, ctx, &args[0])
                    .map(|card| card.owner == ctx.state.current)
                    .unwrap_or(false),
            ),
            // host_prims_a.py:138-140 `IsArtillery`; the other type predicates already exist (IsTank/IsInfantry/...)
            IS_ARTILLERY => Value::Bool(kind_is(arena, ctx, &args[0], crate::carddb::CardType::Artillery)),
            // library.py:60 `NotEqual_BoolBool`
            NOT_EQUAL_BOOL_BOOL => Value::Bool(truthy(arena, ctx, &args[0]) != truthy(arena, ctx, &args[1])),
            // host.py:19-23 `_ATTACK_ENCRYPTION`: the headless host stores the plaintext attack
            SET_AND_ENCRYPT_ATTACK => {
                let value = args.get(1).map(|v| v.as_int()).unwrap_or(0);
                write_card(arena, ctx, &args[0], |card| card.attack = value);
                Value::None
            }
            // host.py:25-29 `_ATTACK_ENCRYPTION`: buff_attack plus its mirror variable `attackBuff`
            SET_AND_ENCRYPT_ATTACK_BUFF => {
                let value = args.get(1).map(|v| v.as_int()).unwrap_or(0);
                write_card(arena, ctx, &args[0], |card| card.buff_attack = value);
                set_mirror_int(arena, ctx, &args[0], "attackBuff", value);
                Value::None
            }
            // host.py:14-16 `_attack_buff_out`: `(None, c.buff_attack)`
            GET_AND_DECRYPT_ATTACK_BUFF => Value::Int(state_card(arena, ctx, &args[0]).map(|c| c.buff_attack).unwrap_or(0)),
            // host_prims_a.py:243-248 `CustomName2HasAttribute`: case-insensitive containment in the mirror customName2
            CUSTOM_NAME2_HAS_ATTRIBUTE => {
                let name = mirror_text(arena, ctx, &args[0], "customName2");
                let attr = text_arg(arena, ctx, &args[1]);
                Value::Bool(contains_ci(&name, &attr))
            }
            // host.py:184-186 `GetTagName`: `str(tag[1][0])` for the ('GameplayTag', [name]) struct, else `str(tag or '')`
            GET_TAG_NAME => {
                let text = match &args[0] {
                    Value::List(id) => {
                        let items = arena.list(*id);
                        if items.len() == 2 {
                            match &items[1] {
                                Value::List(names) => arena
                                    .list(*names)
                                    .first()
                                    .map(|v| value_text(arena, ctx, v))
                                    .unwrap_or_default(),
                                other => value_text(arena, ctx, other),
                            }
                        } else {
                            value_text(arena, ctx, &args[0])
                        }
                    }
                    Value::None => String::new(),
                    other => value_text(arena, ctx, other),
                };
                dynamic_text(arena, ctx, &text)
            }
            // json_bp.py:91-92 `JsonMake` -> JsonBox('{}'); the host keeps a JsonValue as its serialized text
            JSON_MAKE => dynamic_text(arena, ctx, "{}"),
            // library.py:34 `GetOrSpawnActor`: presentation actors have no counterpart in a headless match; the host
            // hands out a fresh placeholder object (only its presence is ever observed)
            GET_OR_SPAWN_ACTOR => {
                let class = intern_dynamic(arena, ctx, "Actor").unwrap_or(0);
                Value::Obj(arena.alloc(crate::value::Obj::new(class)))
            }
            // library.py:35 `MakeRandomStream` (`random_stream.py:35-37`): a seeded client stream, handed out as a
            // handle into `GameState::random_streams`
            MAKE_RANDOM_STREAM => {
                let seed = args.first().map(|v| v.as_int()).unwrap_or(0);
                ctx.state.random_streams.push(crate::state::ClientRandom::new(seed));
                Value::Int(ctx.state.random_streams.len() as i32 - 1)
            }
            // host.py:167-173 `RandomIntegerInRangeFromStream`: UE RandRange over the given stream (or the client's card
            // stream when the blueprint's stream variable is still null, exactly the reference's fallback)
            RANDOM_INTEGER_IN_RANGE_FROM_STREAM => {
                let lo = args.get(args.len().saturating_sub(2)).map(|v| v.as_int()).unwrap_or(0);
                let hi = args.last().map(|v| v.as_int()).unwrap_or(0);
                let (lo, hi) = if hi < lo { (hi, lo) } else { (lo, hi) };
                let handle = stream_handle(ctx, args.first());
                let result = match handle {
                    Some(index) => ctx.state.random_streams[index].range(lo, hi),
                    None => ctx.state.client_random.range(lo, hi),
                };
                if std::env::var_os("KARDS_RANDOM_TRACE").is_some() {
                    eprintln!("[random] {:?} range({},{})={} caller={:?}", handle, lo, hi, result, ctx.current_fn);
                }
                Value::Int(result)
            }
            // host.py:100 `Array_ShuffleFromStream`: `shuffle_with_draws` (kards_headless/ue_shuffle.py) - UE draws a
            // RandRange(index, last) for EVERY element, including the final [last, last], and swaps in place.
            ARRAY_SHUFFLE_FROM_STREAM => {
                if let Value::List(id) = &args[0] {
                    let mut items = arena.list(*id).to_vec();
                    if std::env::var_os("KARDS_RANDOM_TRACE").is_some() {
                        let names: Vec<_> = items.iter().map(|item| {
                            let name = mirror_field_value(arena, ctx, item, "name");
                            text_arg(arena, ctx, &name)
                        }).collect();
                        eprintln!("[shuffle-input] caller={:?} items={:?}", ctx.current_fn, names);
                    }
                    let last = items.len() as i32 - 1;
                    for index in 0..items.len() as i32 {
                        let selected = match stream_handle(ctx, args.get(1)) {
                            Some(stream) => ctx.state.random_streams[stream].range(index, last),
                            None => ctx.state.client_random.range(index, last),
                        };
                        if std::env::var_os("KARDS_RANDOM_TRACE").is_some() {
                            eprintln!("[shuffle] range({},{})={} caller={:?}", index, last, selected, ctx.current_fn);
                        }
                        if selected >= index && selected <= last {
                            items.swap(index as usize, selected as usize);
                        }
                    }
                    arena.replace_list(*id, items);
                }
                Value::None
            }
            // host_prims_a.py:566-568 / :583-585: both read the buff part of the kredit cost (`kreditBuff`)
            GET_AND_DECRYPT_KREDIT_BUFF => Value::Int(state_card(arena, ctx, &args[0]).map(|c| c.buff_cost).unwrap_or(0)),
            GET_KREDIT_TEMP_BUFF_AMOUNT => Value::Int(state_card(arena, ctx, &args[0]).map(|c| c.buff_cost).unwrap_or(0)),
            // host_prims_a.py:836-845 `HasIntel` / `getIntel`: the intel amount (`cipher`)
            HAS_INTEL => Value::Bool(state_card(arena, ctx, &args[0]).map(|c| c.cipher > 0).unwrap_or(false)),
            GET_INTEL => Value::Int(state_card(arena, ctx, &args[0]).map(|c| c.cipher).unwrap_or(0)),
            // The blueprint can spend or grant an attack before the action syncs back.
            HAS_ATTACK_LEFT => {
                let attacks_left = mirror_field_value(arena, ctx, &args[0], "attackLeft");
                Value::Bool(match attacks_left {
                    Value::Int(count) => count > 0,
                    _ => state_card(arena, ctx, &args[0]).is_some_and(|card| card.attacks_left > 0),
                })
            }
            // host_prims_a.py:501-504 `IsPinned`
            IS_PINNED => Value::Bool(state_card(arena, ctx, &args[0]).map(|c| c.pinned).unwrap_or(false)),
            // host_prims_a.py:517-527 `ShouldGotchaTrigger`: activated, not destroyed, and the triggering card belongs to
            // the other side (the Python host added that owner check to the C# behaviour)
            SHOULD_GOTCHA_TRIGGER => {
                let countermeasure = state_card(arena, ctx, &args[0]);
                let mut should = countermeasure
                    .map(|card| card.gotcha_activated > 0 && !card.destroyed)
                    .unwrap_or(false);
                // With no triggering card, end-of-turn countermeasures respond to
                // the opponent's turn, not the turn on which they were armed.
                if ctx.ending_turn_event && args.get(1).is_none_or(|v| matches!(v, Value::None)) {
                    if let Some(card) = countermeasure {
                        should &= card.owner != ctx.state.current;
                    }
                }
                if std::env::var("KARDS_GOTCHA_TRACE").is_ok() {
                    let other = args.get(1).and_then(|v| state_card(arena, ctx, v)).map(|c| (c.id, c.owner));
                    eprintln!(
                        "[should-gotcha] me={:?} activated/destroyed={:?} other={:?} -> {}",
                        countermeasure.map(|c| (c.id, c.owner)),
                        countermeasure.map(|c| (c.gotcha_activated, c.destroyed)),
                        other,
                        should
                    );
                }
                if should && args.len() > 1 {
                    if let (Some(me), Some(other)) = (countermeasure, state_card(arena, ctx, &args[1])) {
                        if other.owner == me.owner {
                            should = false;
                        }
                    }
                }
                Value::Bool(should)
            }
            // host_prims_a.py:620-631 `getCardsBuffedByThisCard`: the boards cards the receiver's attack buff reaches
            GET_CARDS_BUFFED_BY_THIS_CARD => {
                let me = state_card(arena, ctx, &args[0]).map(|card| card.id).unwrap_or(-1);
                let mut ids = Vec::new();
                if me > 0 {
                    for side in [crate::state::Side::Left, crate::state::Side::Right] {
                        for card_id in ctx.state.player(side).board.clone() {
                            if let Some(card) = ctx.state.card(card_id) {
                                let mirror_sources = arena.card_objs.get(&card_id).copied().map(|obj| {
                                    let sources = mirror_field_value(arena, ctx, &Value::Obj(obj), "buffsFromCards");
                                    map_entry_index(arena, ctx, &sources, &Value::Int(me)).is_some()
                                }).unwrap_or(false);
                                if mirror_sources || card.attack_buff_by_source.get(&me).copied().unwrap_or(0) != 0 {
                                    ids.push(Value::Int(card_id));
                                }
                            }
                        }
                    }
                }
                Value::List(arena.alloc_list(ids))
            }
            // host_prims_a.py:131-135 `IsBomber`
            IS_BOMBER => Value::Bool(kind_is(arena, ctx, &args[0], crate::carddb::CardType::Bomber)),
            // host_prims_a.py:731 `GetFrameCount`: the engine's step counter
            GET_FRAME_COUNT => Value::Int(ctx.state.steps as i32),
            // host.py:163-166 `GetObjectClass`: a KObj('Class') carrying the receiver's class name and defId
            GET_OBJECT_CLASS => {
                let source = args.first().cloned().unwrap_or(Value::None);
                let class_id = intern_dynamic(arena, ctx, "Class").unwrap_or(0);
                let obj = arena.alloc(crate::value::Obj::new(class_id));
                if let Value::Obj(src) = source {
                    let class_name = arena.obj(src).map(|o| text_of(arena, ctx, o.class)).unwrap_or_default();
                    let class_field = intern_dynamic(arena, ctx, "className");
                    let class_value = dynamic_text(arena, ctx, &class_name);
                    if let Some(field) = class_field {
                        arena.set_var(obj, field, class_value);
                    }
                    let def_field = intern_dynamic(arena, ctx, "defId");
                    if let Some(field) = def_field {
                        let def_id = arena.get_var(src, field);
                        arena.set_var(obj, field, def_id);
                    }
                }
                Value::Obj(obj)
            }
            // library.py:144-149 `MatchesTag`: exact, or the candidate is the same tag or one of its children
            MATCHES_TAG => {
                let left = tag_text_of(arena, ctx, &args[0]);
                let right = tag_text_of(arena, ctx, args.get(1).unwrap_or(&Value::None));
                Value::Bool(
                    !left.is_empty()
                        && !right.is_empty()
                        && (left == right || left.starts_with(&format!("{}.", right))),
                )
            }
            // json_bp.py:130-135 / :142-144 `Conv_JsonValueToObject` / `Conv_JsonObjectToString`: a JSON box is its
            // serialized text; a non-object (or unparsable) value reads as "{}"
            CONV_JSON_VALUE_TO_OBJECT | CONV_JSON_OBJECT_TO_STRING => json_object_text(arena, ctx, &args[0]),
            // --- P1: T3 natives the Python reference misses too (Lead instruction: implement the lenient null) -------
            // `kismet/sim/session.py:189` sets `host.lenient = True`, so an unimplemented native records a miss and
            // answers null. These are presentation / network / savegame lookups with no headless counterpart; the null
            // is exactly what the reference host returns, so the blueprint's truthiness checks follow the same path.
            GET_ALL_ACTORS_OF_CLASS
            | GET_ALL_WIDGETS_OF_CLASS
            | GET_ACTOR_OF_CLASS
            | GET_PLAYER_CONTROLLER
            | GET_ENGINE_SUBSYSTEM
            | LOAD_GAME_FROM_SLOT
            | CREATE_SAVE_GAME_OBJECT
            | GET_GAME_INSTANCE
            | GET_GAME_INSTANCE_SUBSYSTEM => Value::None,
            // host_prims_a.py:194-198 `IsAntiAir`: the receiver's card type
            IS_ANTI_AIR => Value::Bool(kind_is(arena, ctx, &args[0], crate::carddb::CardType::AntiAir)),
            // host_prims_a.py:572-579 `setAndEncryptKreditBuff`: a buff change moves the engine's paid cost with it
            SET_AND_ENCRYPT_KREDIT_BUFF => {
                let new = args.get(1).map(|v| v.as_int()).unwrap_or(0);
                write_card(arena, ctx, &args[0], |card| {
                    // Keep the signed total so removing a discount restores the original cost.
                    // GameState::play_cost clamps the amount payable to zero.
                    card.kredit_cost += new - card.buff_cost;
                    card.buff_cost = new;
                });
                Value::None
            }
            // library.py:73 `IsValidClass` = `o is not None`
            IS_VALID_CLASS => Value::Bool(!args.first().map(|v| v.is_none()).unwrap_or(true)),
            // host_prims_a.py:850-857 `RemoveGameplayTag`: drop the tag from the mirror's `gameplayTags` list
            REMOVE_GAMEPLAY_TAG => {
                let tag = text_arg(arena, ctx, args.get(2).unwrap_or(&Value::None));
                if let Some((obj, field)) = mirror_field(arena, ctx, &args[0], "gameplayTags") {
                    if let Value::List(list_id) = arena.get_var(obj, field) {
                        let kept: Vec<Value> = arena
                            .list(list_id)
                            .iter()
                            .filter(|item| text_arg(arena, ctx, item) != tag)
                            .cloned()
                            .collect();
                        arena.replace_list(list_id, kept);
                    }
                }
                Value::Bool(true)
            }
            // host_prims_a.py:674-676 `GetEnumeratorValueFromIndex`: the Python host returns a[2], which for the math
            // call `H.math(name, [enum, index])` is the index (the last argument in the emitted call)
            GET_ENUMERATOR_VALUE_FROM_INDEX => Value::Int(args.last().map(|v| v.as_int()).unwrap_or(0)),
            // library.py:38 `GetValidValue`: identity
            GET_VALID_VALUE => args.first().cloned().unwrap_or(Value::None),
            // host_prims_a.py:126-129 `IsFighter`
            IS_FIGHTER => Value::Bool(kind_is(arena, ctx, &args[0], crate::carddb::CardType::Fighter)),
            // host_prims_a.py:688-689 `BranchOnProviderWithEditorTestSupport`: the reference host answers its out
            // parameter `false` (a headless match never runs the editor test path)
            BRANCH_ON_PROVIDER_WITH_EDITOR_TEST_SUPPORT => Value::Bool(false),
            // --- D 档：Python 参考同样缺失的 host 调用（`session.py:189` lenient → `_miss` 记录并返回 null）------
            // 这些是存档/表现/平台/日志类调用，没有无头对局语义；返回 null 让蓝图的真值判断走与参考相同的 else 路径。
            // `BranchOnConfiguration` 的 out 参数是 bool，参考里 out 保持声明默认值 false。
            BRANCH_ON_CONFIGURATION => Value::Bool(false),
            SAVE_GAME_TO_SLOT
            | MAKE_TRANSFORM
            | GET_STRING
            | LOG_ERROR
            | STARTS_WITH
            | GET_STATIC_TYPE
            | GET_STATIC_KREDITS
            | DIVIDE_DOUBLE_DOUBLE
            | GET_INT
            | GET_BOOL
            | STACK_TRACE
            | PRINT_TEXT
            | REPLACE
            | GET_TIME_SECONDS
            | GET_REAL_TIME_SECONDS => Value::None,
            // library.py:49 `Multiply_DoubleDouble`: a * b
            MULTIPLY_DOUBLE_DOUBLE => Value::Float((as_float(&args[0]) * as_float(&args[1])) as f32),
            // library.py:70 `EndsWith`: str(s).endswith(suffix) (the case flag is ignored by the reference host)
            ENDS_WITH => Value::Bool(text_arg(arena, ctx, &args[0]).ends_with(&text_arg(arena, ctx, &args[1]))),
            // json_bp.py:137-139 `Conv_StringToJsonObject`: parse an object, anything else reads as "{}"
            CONV_STRING_TO_JSON_OBJECT => json_object_text(arena, ctx, &args[0]),
            // --- D 档（续）：Python 参考同样缺失，lenient null 对齐 ------------------------------------------------
            BEGIN_DEFERRED_ACTOR_SPAWN_FROM_CLASS
            | DATE_TIME_FROM_STRING
            | TRY_GET_DECK_CODE_FROM_CARD_TYPE
            | STRING_EXPLODE
            | GREATER_DATE_TIME_DATE_TIME
            | CREATE
            | K2_CLEAR_AND_INVALIDATE_TIMER_HANDLE
            | GET_DATA_TABLE_ROW_NAMES
            | BRANCH_ON_PLATFORM_TYPE
            | IS_CONSOLE
            | HAS_ROLE
            | GET_STATIC_FACTION
            | ADD_CHILD_TO_VERTICAL_BOX
            | ADD_VECTOR_VECTOR
            | SUBTRACT_DOUBLE_DOUBLE
            | RANDOM_FLOAT_IN_RANGE
            | HAS_MOVEMENT_LEFT
            | IS_INPUT_KEY_DOWN
            | MULTIPLY_INT_FLOAT
            | FINISH_SPAWNING_ACTOR
            | GET_VIEWPORT_SIZE
            | LESS_DATE_TIME_DATE_TIME
            | TRY_GET_CARD_TYPE_FROM_DECK_CODE
            | SET_PLAYING_SIDE
            | GET_CLIENT_SIDE_INFO
            | IS_CLIENT_PLAYING
            | BREAKVECTOR2D
            | ADD_DOUBLEDOUBLE
            | GETCURRENTCULTURE
            | MULTIPLYMULTIPLY_FLOATFLOAT
            | GREATER_DOUBLEDOUBLE
            | ISMOBILE
            | SETNAMEPROPERTYBYNAME
            | MAKEVECTOR
            | BREAKVECTOR
            | K2_GETCOMPONENTLOCATION
            | GETTRANSFORM
            | K2_GETACTORLOCATION
            | CREATECOPY
            | DELAY
            | SETUPSIDESINBATTLE
            | SETSESSION
            | GETJSONARRAY
            | GETCARDBACKASSET
            | GETINPUTTOUCHSTATE
            | CARDEFFECTTOEFFECTBAR
            | GETCURRENTACTIONID
            | ADDACTIONWITHSUB
            | FMIN
            | JOINSTRINGARRAY
            | SETISRECONECTING
            | ISCHECKED
            | GETUSERWIDGETOBJECT
            | FCEIL
            | RIGHT
            | CONTAINS
            | CONV_BOOLTOSTRING
            | APPLYGAMEPLAYEFFECT
            | SETEXTRAPLAYTRIGGERS
            | GETSTATICCARDSET
            | DOESEFFECTTAGEXIST
            | MINOFINTARRAY
            | MAKEGAMEPLAYTAGCONTAINERFROMARRAY
            | UPDATEEXTRAPLAYTRIGGERS
            | REMOVEGAMEPLAYEFFECTBYINSTIGATOR
            | INITIALIZEGAMESTATE
            | SETBOOLPROPERTYBYNAME
            | GETALLCHILDRENGAMEPLAYTAGSASSTRINGS
            | SETVISIBILITY
            | ISINVIEWPORT
            | GETGAMEUSERSETTINGS
            | PLAYANIMATION
            | RESETMATCHVARIABLE
            | ISVISIBLE
            | ADDTOVIEWPORT
            | CONV_BOOLTOBYTE
            | GETHUD
            | GETATTACHEDACTORS
            | REPLACEINLINE
            | GETPLAYERLIBRARY
            | FROMSECONDS
            | GETPRIMARYASSETIDLIST
            | ISSIMULATINGINEDITOR
            | MAKEBRUSHFROMMATERIAL
            | MAKEBRUSHFROMTEXTURE
            | GETCURRENTLEVELNAME
            | ACTORHASTAG
            | GETPROJECTVERSION
            | GREATEREQUAL_DATETIMEDATETIME
            | LESSEQUAL_DATETIMEDATETIME
            | MAKEDATETIME
            | GETABSOLUTESIZE
            | LOADLANGUAGESETTINGS
            | DOESSAVEGAMEEXIST
            | SETDOUBLEPROPERTYBYNAME
            | GETSUBSTRING
            | ISVALIDINTERFACE
            | HASACTIVECOUNTDOWNEFFECT
            | GETRELATIVETRANSFORM
            | SETSTRINGPROPERTYBYNAME
            | DEPROJECTSCREENTOWORLD
            | MAKEROTATOR
            | GETONATTACKVISUALS
            | LOADOTHERSETTINGS
            | SETHIDDENINGAME
            | FCLAMP
            | GETOTHERSIDEINFO
            | SELECTFLOAT
            | ISCONNECTED
            | ISDRAFTMATCH
            | GETOPPONENTSIDEHANDLOCATION
            | SELECTVECTOR
            | MAKELITERALSTRING
            | ISPLAYING
            | BREAKTRANSFORM
            | PLAYFROMSTART
            | PROJECTWORLDTOSCREEN
            | GETATTACHPARENT
            | NOTEQUALEXACTLY_VECTOR2DVECTOR2D
            | PROJECTWORLDLOCATIONTOSCREEN
            | GETSTATICATTACK
            | SETOBJECTPROPERTYBYNAME
            | EQUALEQUAL_CLASSCLASS
            | SETTEXTPROPERTYBYNAME
            | ADDCARD
            | GETDECKCODE
            | GETSTRINGFROMCLIPBOARD
            | BREAKDATETIME
            | CONVERTCARDSETENUMTOSNAKECASE
            | CHANGECARDBACK
            | GETPLATFORMNAME
            | CONV_BOOLTOTEXT
            | GETPACKAMOUNTSINOFFER
            | GETSTATICEXILEFACTION
            | ENUMCOMPARETYPE => Value::None,
            // GetPlayingSide / GetClientSide / GetOpponentSide are handled in the `DoneMulti` preamble above.
            // host_prims_a.py:884-892 `getStaticVeteranUpgrade`: the static object of the card's veteran upgrade
            GET_STATIC_VETERAN_UPGRADE => {
                let veteran = card_def(arena, ctx, &args[0]).and_then(|def| def.veteran_upgrade_id.clone());
                match veteran.and_then(|id| ctx.db.and_then(|db| db.get(&id).cloned())) {
                    Some(def) => static_card_value(arena, ctx, &def),
                    None => Value::None,
                }
            }
            // --- A 档（CardDb 接线后）：真实语义 ---------------------------------------------------------------
            // host_prims_a.py:799-802 `GetStaticCard(cardName)`: a synthetic card object for the definition
            GET_STATIC_CARD => {
                let name = text_arg(arena, ctx, args.get(1).unwrap_or(&Value::None));
                match ctx.db.and_then(|db| db.resolve(&name)) {
                    Some(def) => {
                        let def = def.clone();
                        static_card_value(arena, ctx, &def)
                    }
                    None => Value::None,
                }
            }
            // host_prims_a.py:605-609 `IsChooseOneCard`: the definition lists choose-one cards
            IS_CHOOSE_ONE_CARD => Value::Bool(
                card_def(arena, ctx, &args[0])
                    .map(|def| !def.choose_one_cards.is_empty())
                    .unwrap_or(false),
            ),
            // host_prims_a.py:739-755 `SpawnObject`
            SPAWN_OBJECT => match args.get(1) {
                Some(value) => spawn_object_value(arena, ctx, value),
                None => Value::None,
            },
            // host_prims_a.py:179-184 `getHasVeteranUpgrade`: the definition has a resolved `*_vet` upgrade
            GET_HAS_VETERAN_UPGRADE => Value::Bool(
                card_def(arena, ctx, &args[0])
                    .map(|def| def.veteran_upgrade_id.is_some())
                    .unwrap_or(false),
            ),
            // host_prims_c.py:57-80 `ResetCardAttributes`: restore the class defaults, keeping identity and zone
            RESET_CARD_ATTRIBUTES => {
                if let Some(def) = card_def(arena, ctx, &args[0]).cloned() {
                    if let Some(card_id) = card_id_of(arena, &args[0]) {
                        if let Some(card) = ctx.state.card_mut(card_id) {
                            card.attack = def.attack;
                            card.defense = def.defense;
                            card.max_defense = def.defense;
                            card.kredit_cost = def.kredits;
                            card.keywords = def.keywords;
                            card.heavy_armor = def.heavy_armor;
                            card.buff_attack = 0;
                            card.buff_attack_from_no_source = 0;
                            card.buff_defense = 0;
                            card.buff_cost = 0;
                            card.attack_buff_by_source.clear();
                            card.suppressed = false;
                            card.pinned = false;
                        }
                        let snapshot = ctx.state.card(card_id).cloned();
                        if let Some(snapshot) = snapshot {
                            arena.sync_card(&snapshot);
                        }
                        if let Some(&obj) = arena.card_objs.get(&card_id) {
                            write_static_defaults(arena, ctx, obj, &def);
                            // host_prims_c.py:78-80: the per-card ability/buff ledgers and the custom fields reset
                            for (name, value) in [
                                // Python _reset_card_attributes() resets these ledgers to fresh dicts. KIR represents
                                // maps as lists of key/value pairs, so an empty list is the equivalent zero value.
                                ("receivedAbilitiesFromCards", Value::List(arena.alloc_list(Vec::new()))),
                                ("buffsFromCards", Value::List(arena.alloc_list(Vec::new()))),
                                ("customName1", dynamic_text(arena, ctx, "")),
                                ("customName2", dynamic_text(arena, ctx, "")),
                                ("customJson", Value::None),
                                ("isSuppressed", Value::Bool(false)),
                                ("attackBuff", Value::Int(0)),
                                ("kreditBuff", Value::Int(0)),
                            ] {
                                if let Some(field) = intern_dynamic(arena, ctx, name) {
                                    arena.set_var(obj, field, value);
                                }
                            }
                        }
                    }
                }
                Value::None
            }
            // host_prims_a.py:828-833 `GetFactionEnum`: the card's client faction number (12 = neutral / unknown)
            GET_FACTION_ENUM => {
                let name = text_arg(arena, ctx, args.get(1).unwrap_or(&Value::None));
                if name.is_empty() {
                    Value::Int(0)
                } else {
                    Value::Int(
                        ctx.db
                            .and_then(|db| db.resolve(&name))
                            .map(|def| crate::carddb::client_faction(&def.faction))
                            .unwrap_or(12),
                    )
                }
            }
            // library.py:196 `Set_RemoveItems`: discard every item of the second array from the set, return None
            SET_REMOVE_ITEMS => {
                if let Value::List(set_id) = &args[0] {
                    let removals = match args.get(1) {
                        Some(Value::List(items)) => arena.list(*items).to_vec(),
                        _ => Vec::new(),
                    };
                    for item in removals {
                        loop {
                            let position = {
                                let entries = arena.list(*set_id);
                                entries.iter().position(|entry| python_eq(arena, ctx, entry, &item))
                            };
                            match position {
                                Some(index) => {
                                    if let Some(list) = arena.list_mut(*set_id) { list.remove(index); }
                                }
                                None => break,
                            }
                        }
                    }
                }
                Value::None
            }
            | LESS_DOUBLEDOUBLE
            | GREATEREQUAL_DOUBLEDOUBLE
            | SUBTRACT_VECTORVECTOR
            | OPPONENTENDEDTURNVIATIMEOUT
            | NEWTURN
            | K2_SETTIMERDELEGATE
            | MAKEVECTOR2D
            | CONV_DOUBLETOVECTOR
            | SETINTPROPERTYBYNAME
            | PAUSE
            | NOTEQUAL_TEXTTEXT
            | RESETCOUNTERS
            | HASANYTAGS
            | ADD_DATETIMETIMESPAN
            | GETOBJECTFROMPRIMARYASSETID
            | LEFT
            | CONV_OBJECTTOSOFTOBJECTREFERENCE
            | UTCNOW
            | SPAWNACTORINTOLEVEL
            | NOTEQUAL_DATETIMEDATETIME
            | GETCULTURESTRINGFORLANGUAGE
            | LOCALTOVIEWPORT
            | ISNUMERIC
            | SETENCRYPTIONKEY
            | ROUND
            | SORTCARDSBYNAME
            | GETALLACTORSWITHTAG
            | LESS_BYTEBYTE
            | MAPRANGECLAMPED
            | FILTERUGCTEXT
            | MULTIPLY_VECTORFLOAT
            | NEARLYEQUAL_FLOATFLOAT
            | COMPOSEROTATORS
            | ABS
            | SELECTROTATOR
            | SPAWNSYSTEMATLOCATION
            | DIVIDE_VECTOR2DVECTOR2D
            | GETDISPLAYNAME
            | GETSTATICDEFENSE
            | CONV_SOFTOBJECTREFERENCETOOBJECT
            | MAKELITERALNAME => Value::None,
            | ENDTURN
            | OPENLEVEL
            | PLAYSOUNDATLOCATION
            | LINETRACEMULTIFOROBJECTS
            | GETSERVERTIME
            | SUBTRACT_VECTOR2DVECTOR2D
            | SPAWNSOUNDATLOCATION
            | CONV_VECTORTOSTRING
            | SETBYTEPROPERTYBYNAME
            | ADD_VECTOR2DVECTOR2D
            | GREATERGREATER_VECTORROTATOR
            | VSIZE2D
            | NEARLYEQUAL_TRANSFORMTRANSFORM
            | SPAWNEMITTERATLOCATION
            | CLASSISCHILDOF
            | CONV_VECTOR2DTOSTRING
            | MULTIPLY_VECTORVECTOR => Value::None,
            | BREAKHITRESULT
            | HASMATCHSTARTED
            | GETKARDSASSETMANAGER
            | LESSEQUAL_DOUBLEDOUBLE
            | FMAX
            | K2_SETACTORRELATIVEROTATION => Value::None,
            | GETOBJECTNAME
            | GETKARDMAP
            | LOADASSET
            | VLERP => Value::None,
            | FINDSUBSTRING
            | CONV_SOFTCLASSREFERENCETOCLASS
            | GETORCREATEWIDGET
            | GETACTORSCALE3D => Value::None,
            | MAKETIMESPAN
            | TOGGLETURNTIMER
            | RANDOMFLOAT
            | RETRIGGERABLEDELAY => Value::None,
            | SETACTORSCALE3D
            | NOTEQUAL_VECTORVECTOR => Value::None,
            | ACTIVATE
            | ADD_SUB_ACTION_DISCARD_CARD
            | ADD_SUB_ACTION_MOVE_CARD_TO_NEW_LOCATION
            | ADDACTIONWITHSUBANDSTATE
            | ADDCHILDTOHORIZONTALBOX
            | ADDCOMPONENT
            | ADDSTATICCARD
            | ADD_VECTORFLOAT
            | ARRAY_RANDOM
            | BATTLE_ASPECT_SIZE_FACTOR
            | BREAKROTATOR
            | CANENDTURN
            | CAPTUREANDSENDPERFORMANCEANALYTICSEVENT
            | CREATEDYNAMICMATERIALINSTANCE
            | DEPROJECTMOUSEPOSITIONTOWORLD
            | DESTROY_SHOW_CASE_HAND_CARD_UTILITY
            | DISCONNECTSESSION
            | DISPLAY_PLAYING_AGAINST_TEXT
            | DO_ON_TURN_ENDED
            | ENABLEINPUT
            | END_MATCH_SAFETY
            | EXPLOSION_PARTICLE_TEST
            | FATALHEARTBEAT
            | FINISHEDEVALUATINGACTIONSFORRECONNECT
            | GET_ENEMY_PLAYER_NAME
            | GET_FACTION_ICON_256_AIR
            | GET_LANGUAGE_ENUM_FROM_CULTURE_STRING
            | GET_SERVER_UTC
            | GET_START_OF_TURN_SPAWN_CARDS
            | GETACTIVESIDE
            | GETACTORBOUNDS
            | GETCLIENTSIDEHANDLOCATION
            | GETENEMYPLAYERBOARDITEM
            | GETFULLSCREENMODE
            | GETMAINTEXTURE
            | GETNEXTACTION
            | GETONPLAYEDFROMHANDVISUALS
            | GETOVERALLSCALABILITYLEVEL
            | GETTIMELINELENGTH
            | GETWIDGET
            | INITIALIZE_MULTIPLAYER_VARIABLES
            | ISHOVERED
            | ISVALIDSOFTOBJECTREFERENCE
            | K2_ADDACTORLOCALROTATION
            | K2_ADDACTORWORLDOFFSET
            | K2_ADDLOCALROTATION
            | K2_DESTROYACTOR
            | K2_DESTROYCOMPONENT
            | K2_GETCOMPONENTTOWORLD
            | K2_SETACTORLOCATION
            | K2_SETACTORRELATIVELOCATION
            | K2_SETACTORRELATIVETRANSFORM
            | K2_SETACTORROTATION
            | K2_SETACTORTRANSFORM
            | K2_SETRELATIVELOCATION
            | K2_SETRELATIVEROTATION
            | K2_SETWORLDTRANSFORM
            | LERP
            | LOGPLAYEREVENT
            | NOTEQUAL_ROTATORROTATOR
            | NOTEQUAL_VECTOR2DVECTOR2D
            | ON_CARD_HEALED
            | ONCOVERTCARDPLAYEDFROMHAND
            | ONCUSTOMFIELDSRECEIVECHANGES
            | OPPONENTMULLIGANTIMEDOUT
            | PLAYWORLDCAMERASHAKE
            | RLERP
            | RECEIVE_ACTION_DISCARD_MULTIPLE_CARDS
            | RECEIVE_ACTION_XACTION_CARD_TO_DRAW_SELECTED
            | RECONNECTDOMULLIGAN
            | REMOVEFROMPARENT
            | REQUESTRENDERUPDATE
            | RESETVARIABLESFORRESYNC
            | SAVEDECKCARDS
            | SELECTTRANSFORM
            | SEND_LOG_EVENT
            | SENDCARDSTOMULLIGAN
            | SET_CARD_HELP_TRANSFORM
            | SET_CARDBACK_REFERENCES_TO_CONTROLLER_AND_LOAD
            | SETACTORHIDDENINGAME
            | SETACTORRELATIVESCALE3D
            | SETACTORTICKENABLED
            | SETALIGNMENTINVIEWPORT
            | SETBOOLPARAMETER
            | SETBRUSHFROMTEXTURE
            | SETCOMPONENTTICKENABLED
            | SETENCRYPTIONKEY
            | SETFADEIN
            | SETFADEOUT
            | SETHORIZONTALALIGNMENT
            | SETIMAGEDATATABLEROW
            | SETISENABLED
            | SETMAXDESIREDHEIGHT
            | SETMOUSELOCATION
            | SETNIAGARAVARIABLEVEC3
            | SETPLAYRATE
            | SETPOSITIONINVIEWPORT
            | SETRELATIVESCALE3D
            | SETRENDERSCALE
            | SETRENDERTRANSFORMPIVOT
            | SETSCALARPARAMETERVALUE
            | SETSOUND
            | SETSTRUCTUREPROPERTYBYNAME
            | SETTEXTRENDERCOLOR
            | SETUSERSPECIFIEDSCALE
            | SETVERTICALALIGNMENT
            | SETWAVEPARAMETER
            | SET_ADDITEMS
            | SPAWNDECALATLOCATION
            | SPECTATEMATCH
            | STARTEVALUATINGACTIONSFORRECONNECT
            | TLERP
            | TOGGLE_TEST_MODE
            | UPDATE_CONTENTBYSELECTEDOFFER
            | UPDATE_OPERABLE_COLOR
            | UPDATEISBNPACKSPURCHASED
            | GETBUFFSFROMCARDSASJSONSTRING
            | ISAIMATCH
            | RESETLASTPINGRECEIVEDTIME
            | RESETLASTPINGSENTTIME => Value::None,
            | SETPRETIMEWARNING => Value::None,
            | WAITINGFOROPPONENTTOSTARTTURN => Value::None,
            | WAITINGFOROPPONENTTOSTARTTURN => Value::None,
            _ => Value::None,
        })
    }
}

/// Resolve an object's `CardDef` through the definition table, or `None`.
///
/// The engine card is authoritative when the object mirrors one (`card defId`), exactly like the Python host's
/// `h.card_(obj).def_`; the mirror's `defId` variable is the fallback for objects without an engine card.
fn card_def<'a>(arena: &Arena, ctx: &'a crate::vm::PrimsCtx, value: &Value) -> Option<&'a crate::carddb::CardDef> {
    let db = ctx.db?;
    if let Some(card_id) = card_id_of(arena, value) {
        if let Some(card) = ctx.state.card(card_id) {
            if let Some(def) = db.get(&card.def_id) {
                return Some(def);
            }
        }
    }
    let Value::Obj(id) = value else { return None };
    let def_field = arena.def_field?;
    let def_id = match arena.get_var(*id, def_field) {
        Value::Str(s) => text_of(arena, ctx, s),
        _ => return None,
    };
    db.get(&def_id)
}

/// Resolve the engine card behind a blueprint object (via its `cardID` variable).
fn card_id_of(arena: &Arena, value: &Value) -> Option<i32> {
    let Value::Obj(id) = value else { return None };
    let field = arena.card_id_field?;
    match arena.get_var(*id, field) {
        Value::Int(card_id) => Some(card_id),
        _ => None,
    }
}

fn state_card<'a>(arena: &Arena, ctx: &'a crate::vm::PrimsCtx, value: &Value) -> Option<&'a crate::state::CardState> {
    ctx.state.card(card_id_of(arena, value)?)
}

fn write_card(arena: &mut Arena, ctx: &mut crate::vm::PrimsCtx, value: &Value, edit: impl FnOnce(&mut crate::state::CardState)) {
    let Some(card_id) = card_id_of(arena, value) else { return };
    let Some(card) = ctx.state.card_mut(card_id) else { return };
    edit(card);
    let snapshot = card.clone();
    arena.sync_card(&snapshot);
}

/// Build a list of mirrored objects for one of a side's zones (0 = board, 1 = hand, 2 = deck).
fn zone_list(arena: &mut Arena, ctx: &crate::vm::PrimsCtx, side: crate::state::Side, zone: u8) -> crate::value::Value {
    let player = ctx.state.player(side);
    let ids: Vec<i32> = match zone {
        0 => player.board.clone(),
        1 => player.hand.clone(),
        _ => player.deck.clone(),
    };
    let mut values = Vec::with_capacity(ids.len());
    for card_id in ids {
        // clone first: mirror_card borrows the arena mutably while the card comes from the state
        let Some(card) = ctx.state.card(card_id).cloned() else { continue };
        let obj = arena.mirror_card(&card);
        values.push(crate::value::Value::Obj(obj));
    }
    let list = arena.alloc_list(values);
    crate::value::Value::List(list)
}

/// `kw_add` / `kw_remove` (host_prims_b.py): set or clear one keyword bit on the engine card and mirror it.
fn keyword_edit(arena: &mut Arena, ctx: &mut crate::vm::PrimsCtx, value: &Value, bit: u32, add: bool) {
    write_card(arena, ctx, value, |c| {
        if add {
            c.keywords |= bit;
        } else {
            c.keywords &= !bit;
        }
    });
}

fn mirror_field(arena: &Arena, ctx: &crate::vm::PrimsCtx, value: &Value, name: &str) -> Option<(crate::value::ObjId, crate::value::StrId)> {
    let Value::Obj(id) = value else { return None };
    let field = intern_text_opt(ctx, name)?;
    Some((*id, field))
}

fn mirror_int(arena: &Arena, ctx: &crate::vm::PrimsCtx, value: &Value, name: &str) -> i32 {
    match mirror_field(arena, ctx, value, name) {
        Some((obj, field)) => arena.get_var(obj, field).as_int(),
        None => 0,
    }
}

fn set_mirror_int(arena: &mut Arena, ctx: &crate::vm::PrimsCtx, value: &Value, name: &str, v: i32) {
    if let Some((obj, field)) = mirror_field(arena, ctx, value, name) {
        arena.set_var(obj, field, Value::Int(v));
    }
}

/// Write a run-time string into one mirror variable (the custom-name suffix bookkeeping); a host without the dynamic
/// string table cannot represent the value, so the write is skipped rather than storing a wrong id.
fn set_mirror_text(arena: &mut Arena, ctx: &crate::vm::PrimsCtx, value: &Value, name: &str, text: &str) {
    let Some((obj, field)) = mirror_field(arena, ctx, value, name) else { return };
    if let Some(id) = intern_dynamic(arena, ctx, text) {
        arena.set_var(obj, field, Value::Str(id));
    }
}

/// `SuffixAdd` (host_prims_b.py:568-580): append one comma-separated tag, idempotently.
fn suffix_add(arena: &mut Arena, ctx: &crate::vm::PrimsCtx, value: &Value, field_name: &str, tag: &str) {
    let current = mirror_text(arena, ctx, value, field_name);
    if !tag.is_empty() && current.split(',').any(|part| part == tag) {
        return;
    }
    let text = if current.is_empty() { tag.to_string() } else { format!("{},{}", current, tag) };
    set_mirror_text(arena, ctx, value, field_name, &text);
}

/// `SuffixRemove` (host_prims_b.py:582-591): drop one tag from the comma-separated list, preserving the order.
fn suffix_remove(arena: &mut Arena, ctx: &crate::vm::PrimsCtx, value: &Value, field_name: &str, tag: &str) {
    let current = mirror_text(arena, ctx, value, field_name);
    let kept: Vec<&str> = current.split(',').filter(|part| !part.is_empty() && *part != tag).collect();
    set_mirror_text(arena, ctx, value, field_name, &kept.join(","));
}

fn mirror_text(arena: &Arena, ctx: &crate::vm::PrimsCtx, value: &Value, name: &str) -> String {
    match mirror_field(arena, ctx, value, name) {
        Some((obj, field)) => match arena.get_var(obj, field) {
            Value::Str(id) => text_of(arena, ctx, id),
            _ => String::new(),
        },
        None => String::new(),
    }
}

fn intern_text_opt(ctx: &crate::vm::PrimsCtx, text: &str) -> Option<crate::value::StrId> {
    ctx.strings.iter().position(|s| s == text).map(|i| i as crate::value::StrId)
}

/// Resolve a `Value::Str` id to its text.
///
/// The id space is the program's string table followed by the arena's dynamic string table (`Arena::string_sink`):
/// static table entries keep their load-time id, and a run-time string (a `Conv_*ToString` result, a card name handed
/// out by `mirror_card`, ...) gets `program.strings.len() + <dynamic index>`. The convention is the one the host has to
/// install (`arena.string_sink = Some(Vec::new())`); when no sink is installed a dynamic id resolves to "".
fn text_of(arena: &Arena, ctx: &crate::vm::PrimsCtx, id: crate::value::StrId) -> String {
    if let Some(text) = ctx.strings.get(id as usize) {
        return text.clone();
    }
    let offset = (id as usize).saturating_sub(ctx.strings.len());
    arena
        .string_sink
        .as_ref()
        .and_then(|table| table.get(offset))
        .cloned()
        .unwrap_or_default()
}

/// `H.obj("BP_Logic_C")` / `h.game_state_ref`: the host's singleton blueprint object of a class. The class name is a
/// run-time interned string (`host_invoke.rs::singleton_named` puts it in `arena.singletons`), so it is resolved through
/// `text_of`, exactly like the Python host's `H.obj` by name.
/// host_base.py::hq_side_of (452): the side of a host HQ object. The object carries isHq and side.
fn hq_side_of(arena: &Arena, ctx: &crate::vm::PrimsCtx, obj: crate::value::ObjId) -> Option<crate::state::Side> {
    let is_hq = ctx.strings.iter().position(|name| name.eq_ignore_ascii_case("isHq"))?;
    if !arena.get_var(obj, is_hq as crate::value::StrId).as_bool() {
        return None;
    }
    let side = arena.side_field.map(|field| arena.get_var(obj, field).as_int()).unwrap_or(0);
    Some(side_of(side))
}

fn host_singleton(arena: &Arena, ctx: &crate::vm::PrimsCtx, class: &str) -> Value {
    arena
        .singletons
        .iter()
        .find(|(class_id, _)| text_of(arena, ctx, **class_id).eq_ignore_ascii_case(class))
        .map(|(_, obj)| Value::Obj(*obj))
        .unwrap_or(Value::None)
}

/// Intern a run-time string: the program's table first (id equality with the emitted constants), then the arena's
/// dynamic table with the `program.strings.len()` offset. `None` when the host installed no string sink.
fn intern_dynamic(arena: &mut Arena, ctx: &crate::vm::PrimsCtx, text: &str) -> Option<crate::value::StrId> {
    if let Some(id) = intern_text_opt(ctx, text) {
        return Some(id);
    }
    let offset = ctx.strings.len();
    let table = arena.string_sink.as_mut()?;
    if let Some(index) = table.iter().position(|s| s == text) {
        return Some((offset + index) as crate::value::StrId);
    }
    table.push(text.to_string());
    Some((offset + table.len() - 1) as crate::value::StrId)
}

/// The old entry point kept for the primitives that only need an id: prefer the program's table, otherwise intern into
/// the dynamic table; `0` when neither is possible (no sink installed).
#[allow(dead_code)]
fn intern_text(arena: &mut Arena, ctx: &crate::vm::PrimsCtx, text: &str) -> crate::value::StrId {
    intern_dynamic(arena, ctx, text).unwrap_or(0)
}

fn side_of(raw: i32) -> crate::state::Side {
    match raw {
        2 => crate::state::Side::Right,
        1 => crate::state::Side::Left,
        _ => crate::state::Side::None_,
    }
}

fn kind_is(arena: &Arena, ctx: &crate::vm::PrimsCtx, value: &Value, want: crate::carddb::CardType) -> bool {
    card_kind(arena, ctx, value) == Some(want)
}

fn loc_of(arena: &Arena, value: &Value) -> i32 {
    match value {
        Value::Obj(id) => match arena.loc_field {
            Some(field) => arena.get_var(*id, field).as_int(),
            None => 0,
        },
        _ => 0,
    }
}

fn intern_well_known(ctx: &crate::vm::PrimsCtx, name: &str) -> Option<crate::value::StrId> {
    ctx.strings.iter().position(|s| s == name).map(|i| i as crate::value::StrId)
}

fn card_kind(arena: &Arena, ctx: &crate::vm::PrimsCtx, value: &Value) -> Option<crate::carddb::CardType> {
    // the engine card is the authoritative source (the Python host's `h.card_(obj).type`); the definition table is only
    // a fallback for objects that are not live engine cards (the VM host does not hand the card table to primitives)
    if let Some(card) = state_card(arena, ctx, value) {
        return Some(card.kind);
    }
    card_def(arena, ctx, value).map(|d| d.kind)
}

// --- helpers for the T1 generic library primitives ---------------------------------------------------------------

/// One primitive's string argument the way the Python host sees it: a null reads as "" first (`host.py:21-28`
/// `_null_defaults` puts "Str" / "Name" / "Concat" / "Len" in the empty-string group), everything else via `str()`.
fn text_arg(arena: &Arena, ctx: &crate::vm::PrimsCtx, value: &Value) -> String {
    match value {
        Value::None => String::new(),
        Value::Str(id) => text_of(arena, ctx, *id),
        other => value_text(arena, ctx, other),
    }
}

/// A `Conv_*ToString` result: `str(v)`, except that the host's `_null_defaults` coerces a null to 0 first
/// (`host.py:27`, "Conv_" is in _NUM) — so a null prints as "0", exactly like the Python side.
fn conv_string(arena: &mut Arena, ctx: &crate::vm::PrimsCtx, value: &Value) -> Value {
    let text = match value {
        Value::None => "0".to_string(),
        other => value_text(arena, ctx, other),
    };
    dynamic_text(arena, ctx, &text)
}

/// Python `str(v)` for the value kinds a blueprint passes around (`library.py` conversions, `KObj.__repr__` lives in
/// `kismet/runtime/host.py:59-60`).
fn value_text(arena: &Arena, ctx: &crate::vm::PrimsCtx, value: &Value) -> String {
    match value {
        Value::None => "None".to_string(),
        Value::Int(v) => v.to_string(),
        Value::Bool(v) => if *v { "True".to_string() } else { "False".to_string() },
        Value::Float(v) => format_python_float(*v),
        Value::Str(id) => text_of(arena, ctx, *id),
        // KObj.__repr__: `f'<{self.cls} {self.vars.get("cardID", "")}>'`
        Value::Obj(id) => match arena.obj(*id) {
            Some(obj) => {
                let class = text_of(arena, ctx, obj.class);
                let card_id = arena
                    .card_id_field
                    .map(|field| match obj.vars.get(&field) {
                        Some(Value::None) | None => String::new(),
                        Some(other) => value_text(arena, ctx, other),
                    })
                    .unwrap_or_default();
                format!("<{} {}>", class, card_id)
            }
            None => String::new(),
        },
        Value::List(id) => {
            let items = arena.list(*id);
            let mut out = String::from("[");
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                out.push_str(&python_repr(arena, ctx, item));
            }
            out.push(']');
            out
        }
    }
}

/// Python `repr(v)` for the elements of a list printed with `str(list)`.
fn python_repr(arena: &Arena, ctx: &crate::vm::PrimsCtx, value: &Value) -> String {
    match value {
        Value::Str(id) => format!("'{}'", text_of(arena, ctx, *id)),
        other => value_text(arena, ctx, other),
    }
}

/// Python `str(float)`: the shortest form that round-trips the f32 (the IR stores doubles as f32).
fn format_python_float(v: f32) -> String {
    if v == v.trunc() && v.abs() < 1e16 {
        format!("{:.1}", v)
    } else {
        format!("{}", v)
    }
}

/// Python truthiness: what `bool(v)` / `not v` / `if v` decide in `library.py` (`IsEmpty`, `Select*`, `BooleanNOR`).
fn truthy(arena: &Arena, ctx: &crate::vm::PrimsCtx, value: &Value) -> bool {
    match value {
        Value::None => false,
        Value::Bool(v) => *v,
        Value::Int(v) => *v != 0,
        Value::Float(v) => *v != 0.0,
        Value::Str(id) => !text_of(arena, ctx, *id).is_empty(),
        Value::List(id) => !arena.list(*id).is_empty(),
        // a KObj has neither __bool__ nor __len__, so it is truthy (`kismet/runtime/host.py:50-60`)
        Value::Obj(_) => true,
    }
}

/// Python `==` between the value kinds the library helpers compare (lists compare element-wise, ints/floats/bools
/// compare numerically, strings compare by text - a run-time interned string may carry a different id than the same
/// text loaded from the program table, and Python compares strings by value).
fn python_eq(arena: &Arena, ctx: &crate::vm::PrimsCtx, a: &Value, b: &Value) -> bool {
    if let (Some(x), Some(y)) = (num_f64(a), num_f64(b)) {
        return x == y;
    }
    match (a, b) {
        (Value::None, Value::None) => true,
        (Value::Str(x), Value::Str(y)) => x == y || text_of(arena, ctx, *x) == text_of(arena, ctx, *y),
        (Value::Obj(x), Value::Obj(y)) => x == y,
        (Value::List(x), Value::List(y)) => {
            let left = arena.list(*x);
            let right = arena.list(*y);
            left.len() == right.len() && left.iter().zip(right.iter()).all(|(l, r)| python_eq(arena, ctx, l, r))
        }
        _ => false,
    }
}

/// The numeric view of a value for the `EqualEqual_DoubleDouble` / `Max` / `Min` family.
fn num_f64(value: &Value) -> Option<f64> {
    match value {
        Value::Int(v) => Some(*v as f64),
        Value::Bool(v) => Some(*v as i32 as f64),
        Value::Float(v) => Some(*v as f64),
        _ => None,
    }
}

/// `Max` / `Min` (`library.py:51`): the Python builtin over the arguments; two int arguments stay int, a float wins.
fn numeric_extreme(args: &[Value], maximum: bool) -> Value {
    let mut best = &args[0];
    let mut best_value = num_f64(best).unwrap_or(0.0);
    for candidate in &args[1..] {
        let candidate_value = num_f64(candidate).unwrap_or(0.0);
        if (maximum && candidate_value > best_value) || (!maximum && candidate_value < best_value) {
            best = candidate;
            best_value = candidate_value;
        }
    }
    best.clone()
}

/// `Len` (`library.py:69`): len(list) / len(str) in code points; a null reads as "" first, numbers raise in Python and
/// report 0 here.
fn python_len(arena: &Arena, ctx: &crate::vm::PrimsCtx, value: &Value) -> i32 {
    match value {
        Value::List(id) => arena.list(*id).len() as i32,
        Value::Str(id) => text_of(arena, ctx, *id).chars().count() as i32,
        _ => 0,
    }
}

/// `Conv_StringToInt` (`library.py:67`): `int(s) if str(s).strip().lstrip('-').isdigit() else 0`.
fn parse_python_int(text: &str) -> i32 {
    let stripped = text.trim();
    let digits = stripped.trim_start_matches('-');
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return 0;
    }
    stripped.parse::<i32>().unwrap_or(0)
}

/// `_json_value(v, 'bool')` (`library.py:22-29` + `Conv_JsonValueToBool` at :44): a null or unboxable value is False.
fn python_json_bool(arena: &Arena, ctx: &crate::vm::PrimsCtx, value: &Value) -> bool {
    let coerced = match value {
        Value::None => return false,
        // host.py:27 coerces a null argument to 0 for names containing "Conv_" before the impl runs
        other => other,
    };
    truthy(arena, ctx, coerced)
}

/// Intern a string produced at run time. The program's table is immutable, so a new value goes into the arena's dynamic
/// table as `program.strings.len() + <index>` (`text_of` resolves that id back); without an installed sink the primitive
/// answers `None` rather than a wrong id. The host installs the sink (`arena.string_sink = Some(Vec::new())`) - that
/// wiring lives in session.rs / replay.rs and is tracked in NATIVE_PORT_LOG.md.
fn dynamic_text(arena: &mut Arena, ctx: &crate::vm::PrimsCtx, text: &str) -> Value {
    match intern_dynamic(arena, ctx, text) {
        Some(id) => Value::Str(id),
        None => Value::None,
    }
}

/// Convert the VM's JSON-compatible scalar/list values to serde values. Card JSON array helpers store primitive
/// arrays as `Value::List`; treating those as null silently drops counters and card-id histories on serialization.
fn value_to_json(arena: &Arena, ctx: &crate::vm::PrimsCtx, value: &Value) -> serde_json::Value {
    match value {
        Value::None => serde_json::Value::Null,
        Value::Bool(v) => serde_json::Value::Bool(*v),
        Value::Int(v) => serde_json::json!(*v),
        Value::Float(v) => serde_json::json!(*v),
        Value::Str(id) => serde_json::Value::String(text_of(arena, ctx, *id)),
        Value::List(id) => serde_json::Value::Array(
            arena.list(*id).iter().map(|entry| value_to_json(arena, ctx, entry)).collect(),
        ),
        // A VM object is a blueprint instance, not a BlueprintJson object.
        Value::Obj(_) => serde_json::Value::Null,
    }
}

/// Convert JSON array/scalar entries back to the values used by typed BlueprintJson array helpers.
fn json_to_value(arena: &mut Arena, ctx: &crate::vm::PrimsCtx, value: &serde_json::Value) -> Value {
    match value {
        serde_json::Value::Null => Value::None,
        serde_json::Value::Bool(v) => Value::Bool(*v),
        serde_json::Value::Number(v) => v.as_i64()
            .map(|n| Value::Int(n as i32))
            .or_else(|| v.as_f64().map(|n| Value::Float(n as f32)))
            .unwrap_or(Value::None),
        serde_json::Value::String(v) => dynamic_text(arena, ctx, v),
        serde_json::Value::Array(v) => {
            let items = v.iter().map(|entry| json_to_value(arena, ctx, entry)).collect();
            Value::List(arena.alloc_list(items))
        }
        // Card helpers currently expose typed bool/int/string arrays; object entries aren't used by these APIs.
        serde_json::Value::Object(_) => Value::None,
    }
}

/// `list.index(item)` with Python equality, or -1 (`Array_Find` / `Array_Contains`, `library.py:163-164`).
fn array_find(arena: &Arena, ctx: &crate::vm::PrimsCtx, container: &Value, needle: &Value) -> i32 {
    match container {
        Value::List(id) => {
            let items = arena.list(*id);
            items
                .iter()
                .position(|item| python_eq(arena, ctx, item, needle))
                .map(|index| index as i32)
                .unwrap_or(-1)
        }
        _ => -1,
    }
}

/// The float view of a numeric value for the `FMod` / `FTrunc` / `Conv_DoubleToString` helpers.
fn as_float(value: &Value) -> f64 {
    match value {
        Value::Float(v) => *v as f64,
        Value::Int(v) => *v as f64,
        Value::Bool(v) => *v as i32 as f64,
        _ => 0.0,
    }
}

// --- helpers for the T2 card-bound natives (host_prims_a.py / host_prims_b.py) -----------------------------------

/// One keyword bit of the engine card behind a blueprint object.
fn card_keyword(arena: &Arena, ctx: &crate::vm::PrimsCtx, value: &Value, bit: u32) -> bool {
    if state_card(arena, ctx, value).is_some_and(|card| card.keywords & bit != 0) { return true; }
    let name = match bit {
        crate::state::kw::SHOCK => "shock",
        crate::state::kw::GUARD => "guard",
        crate::state::kw::BLITZ => "blitz",
        crate::state::kw::AMBUSH => "ambush",
        crate::state::kw::SMOKESCREEN => "smokescreen",
        crate::state::kw::FURY => "fury",
        crate::state::kw::MOBILIZE => "mobilize",
        crate::state::kw::IMMUNE => "immune",
        crate::state::kw::PINCER => "pincer",
        _ => return false,
    };
    let ledger = mirror_field_value(arena, ctx, value, "receivedAbilitiesFromCards");
    let Value::List(id) = ledger else { return false };
    for i in 0..arena.list(id).len() {
        let Some((key, entry)) = map_pair(arena, &Value::List(id), i) else { continue };
        if !text_arg(arena, ctx, &key).eq_ignore_ascii_case(name) { continue; }
        let Value::List(fields) = entry else { continue };
        for j in 0..arena.list(fields).len() {
            let Some((field, sources)) = map_pair(arena, &Value::List(fields), j) else { continue };
            let field = text_arg(arena, ctx, &field).to_ascii_lowercase();
            if std::env::var_os("KARDS_KEYWORD_TRACE").is_some() { eprintln!("[keyword-ledger] {} {} {:?} truth={}", name, field, sources, truthy(arena, ctx, &sources)); }
            if field.starts_with("cardsgivingability") && truthy(arena, ctx, &sources) { return true; }
        }
    }
    false
}

/// `HasCustomAbilityFromCard` reads the per-giver ledger written by `CustomAbilityAdd`.
pub(crate) fn has_custom_ability(vm: &mut crate::vm::Vm, card: Value, ability: &str) -> bool {
    let ctx = crate::vm::PrimsCtx {
        strings: &vm.program.strings,
        db: vm.db.as_deref(),
        state: &mut vm.state,
        current_fn: None,
        ending_turn_event: false,
    };
    has_custom_ability_from_card(&vm.arena, &ctx, &card, ability, None)
}

fn has_custom_ability_from_card(
    arena: &Arena,
    ctx: &crate::vm::PrimsCtx,
    card: &Value,
    ability: &str,
    giver_arg: Option<&Value>,
) -> bool {
    let ledger = mirror_field_value(arena, ctx, card, "receivedAbilitiesFromCards");
    if let Value::List(id) = ledger {
        for i in 0..arena.list(id).len() {
            let Some((key, entry)) = map_pair(arena, &Value::List(id), i) else { continue };
            if !text_arg(arena, ctx, &key).eq_ignore_ascii_case(ability) {
                continue;
            }

            let mut givers = Vec::new();
            if let Value::List(fields) = entry {
                for j in 0..arena.list(fields).len() {
                    let Some((field, sources)) = map_pair(arena, &Value::List(fields), j) else { continue };
                    if !text_arg(arena, ctx, &field).eq_ignore_ascii_case("cardsGivingAbility") {
                        continue;
                    }
                    if let Value::List(source_ids) = sources {
                        givers.extend(arena.list(source_ids).iter().filter_map(|source| {
                            match source {
                                Value::Int(id) => Some(*id),
                                Value::Str(id) => text_of(arena, ctx, *id).trim().parse::<i32>().ok(),
                                _ => None,
                            }
                        }));
                    }
                    break;
                }
            }

            if givers.is_empty() {
                return true;
            }
            let giver = match giver_arg {
                Some(Value::Int(id)) => Some(*id),
                Some(Value::Bool(value)) => Some(*value as i32),
                Some(Value::Float(value)) => Some(value.trunc() as i32),
                Some(Value::Str(id)) => text_of(arena, ctx, *id).trim().parse::<i32>().ok(),
                _ => None,
            };
            return giver.map(|id| givers.contains(&id)).unwrap_or(true);
        }
    }
    contains_ci(&ability_of(arena, ctx, card), ability)
}

/// `isBuffedByCard` also gates callbacks for cards marked with a source-attributed ability
/// before deployment (for example Zhukov's `custom` marker). Those cards have no attack
/// delta yet, so the attack-only ledger would incorrectly reject their deployment callback.
fn has_any_received_ability_from_card(
    arena: &Arena,
    ctx: &crate::vm::PrimsCtx,
    card: &Value,
    giver: i32,
) -> bool {
    let ledger = mirror_field_value(arena, ctx, card, "receivedAbilitiesFromCards");
    let Value::List(abilities) = ledger else { return false };
    for i in 0..arena.list(abilities).len() {
        let Some((_, entry)) = map_pair(arena, &Value::List(abilities), i) else { continue };
        let Value::List(fields) = entry else { continue };
        for j in 0..arena.list(fields).len() {
            let Some((field, sources)) = map_pair(arena, &Value::List(fields), j) else { continue };
            if !text_arg(arena, ctx, &field).eq_ignore_ascii_case("cardsGivingAbility") {
                continue;
            }
            if let Value::List(source_ids) = sources {
                if arena.list(source_ids).iter().any(|source| match source {
                    Value::Int(id) => *id == giver,
                    Value::Str(id) => text_of(arena, ctx, *id).trim().parse::<i32>().ok() == Some(giver),
                    _ => false,
                }) {
                    return true;
                }
            }
        }
    }
    false
}

/// `_contains_ci` (host_prims_a.py:68-70): `needle.upper() in hay.upper()`.
fn contains_ci(hay: &str, needle: &str) -> bool {
    hay.to_lowercase().contains(&needle.to_lowercase())
}

/// `AbilityOf` (host_prims_b.py:626-629): the mirror's `customName` plus the card's definition id.
fn ability_of(arena: &Arena, ctx: &crate::vm::PrimsCtx, value: &Value) -> String {
    let custom = mirror_text(arena, ctx, value, "customName");
    let def_id = state_card(arena, ctx, value)
        .map(|card| card.def_id.clone())
        .or_else(|| card_def(arena, ctx, value).map(|def| def.id.clone()))
        .unwrap_or_default();
    format!("{},{}", custom, def_id)
}

/// `HasAbilityToken` (host_prims_b.py:632-634): a non-empty token contained case-insensitively in the ability text.
fn has_ability_token(arena: &Arena, ctx: &crate::vm::PrimsCtx, value: &Value, token: &str) -> bool {
    !token.is_empty() && contains_ci(&ability_of(arena, ctx, value), token)
}

/// `TagMatch` (host_prims_b.py:638-674): the game's gameplay tags reduced to keyword bits and card types. The tail
/// that reads `CardDef.tags` is not reachable from a primitive (the VM host leaves `ctx.db` empty), so an unknown tag
/// answers false - the same answer the Python host gives for a card whose definition carries no tag.
fn tag_match(arena: &Arena, ctx: &crate::vm::PrimsCtx, value: &Value, tag: &str) -> bool {
    let lower = tag.to_lowercase();
    if lower.is_empty() {
        return false;
    }
    let card = state_card(arena, ctx, value);
    if card.is_none() {
        return card_def(arena, ctx, value).is_some_and(|def| {
            def.raw.get("GameplayTags").and_then(|tags| tags.as_array()).is_some_and(|tags|
                tags.iter().filter_map(|tag| tag.as_str())
                    .any(|tag| !tag.is_empty() && lower.contains(&tag.to_lowercase())))
        });
    }
    let card = card.unwrap();
    use crate::state::kw;
    for (needle, bit) in [
        ("guard", kw::GUARD),
        ("blitz", kw::BLITZ),
        ("smokescreen", kw::SMOKESCREEN),
        ("ambush", kw::AMBUSH),
        ("veteran", kw::VETERAN),
        ("covert", kw::COVERT),
        ("fury", kw::FURY),
        ("mobilize", kw::MOBILIZE),
        ("heavyarmor", kw::HEAVY_ARMOR),
    ] {
        if lower.contains(needle) {
            return card.keywords & bit != 0;
        }
    }
    use crate::carddb::CardType;
    for (needle, kind) in [
        ("infantry", CardType::Infantry),
        ("tank", CardType::Tank),
        ("artillery", CardType::Artillery),
        ("fighter", CardType::Fighter),
        ("bomber", CardType::Bomber),
    ] {
        if lower.contains(needle) {
            return card.kind == kind;
        }
    }
    ctx.db.and_then(|db| db.resolve(&card.def_id)).is_some_and(|def| {
        def.raw.get("GameplayTags").and_then(|tags| tags.as_array()).is_some_and(|tags|
            tags.iter().filter_map(|tag| tag.as_str())
                .any(|tag| !tag.is_empty() && lower.contains(&tag.to_lowercase())))
    })
}

/// Python `is` between two value references: objects/lists/strings compare their arena id, `None is None` is true, and
/// primitive values compare by value (the CPython small-value cache makes that the faithful reading).
fn python_identity(arena: &Arena, a: &Value, b: &Value) -> bool {
    let _ = arena;
    match (a, b) {
        (Value::None, Value::None) => true,
        (Value::Obj(x), Value::Obj(y)) => x == y,
        (Value::List(x), Value::List(y)) => x == y,
        (Value::Str(x), Value::Str(y)) => x == y,
        _ => a == b,
    }
}

/// A stream handle: `MakeRandomStream` hands out `Value::Int(index)` into `GameState::random_streams`. Anything else
/// (null, a non-index int) means "the blueprint's stream variable is unset", which the Python host treats as the
/// client's card stream (`host.py:169-172`).
fn stream_handle(ctx: &crate::vm::PrimsCtx, value: Option<&Value>) -> Option<usize> {
    match value {
        Some(Value::Int(index)) if *index >= 0 && (*index as usize) < ctx.state.random_streams.len() => {
            Some(*index as usize)
        }
        _ => None,
    }
}

/// `_tag_text` (`library.py:136-141`): a GameplayTag struct is the two-tuple ('GameplayTag', [name]).
fn tag_text_of(arena: &Arena, ctx: &crate::vm::PrimsCtx, value: &Value) -> String {
    match value {
        Value::List(id) => {
            let items = arena.list(*id);
            if items.len() == 2 {
                match &items[1] {
                    Value::List(names) => arena
                        .list(*names)
                        .first()
                        .map(|first| text_arg(arena, ctx, first))
                        .unwrap_or_default(),
                    other => text_arg(arena, ctx, other),
                }
            } else {
                String::new()
            }
        }
        Value::None => String::new(),
        other => text_arg(arena, ctx, other),
    }
}

/// `json_bp.py:54-58 / :79-86`: parse a JSON box's text; a non-object value reads as the empty object "{}".
fn json_object_text(arena: &mut Arena, ctx: &crate::vm::PrimsCtx, value: &Value) -> Value {
    let text = match value {
        Value::Str(id) => text_of(arena, ctx, *id),
        Value::None => String::new(),
        other => value_text(arena, ctx, other),
    };
    let object = serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .filter(|parsed| parsed.is_object())
        .map(|parsed| parsed.to_string())
        .unwrap_or_else(|| "{}".to_string());
    dynamic_text(arena, ctx, &object)
}

/// The value of one mirror variable of a blueprint object (used by the `j_veteran` / `hasAlpine` flags).
fn mirror_field_value(arena: &Arena, ctx: &crate::vm::PrimsCtx, value: &Value, name: &str) -> Value {
    match mirror_field(arena, ctx, value, name) {
        Some((obj, field)) => arena.get_var(obj, field),
        None => Value::None,
    }
}

/// One entry of the list-of-`[key, value]`-pairs the IR uses in place of a dict: `(key, value)` cloned out of the arena.
fn map_pair(arena: &Arena, container: &Value, index: usize) -> Option<(Value, Value)> {
    let Value::List(id) = container else { return None };
    let pairs = arena.list(*id);
    let Value::List(pair_id) = pairs.get(index)? else { return None };
    let pair = arena.list(*pair_id);
    if pair.len() != 2 {
        return None;
    }
    Some((pair[0].clone(), pair[1].clone()))
}

fn map_entry_index(arena: &Arena, ctx: &crate::vm::PrimsCtx, container: &Value, key: &Value) -> Option<usize> {
    let Value::List(id) = container else { return None };
    (0..arena.list(*id).len()).find(|index| {
        map_pair(arena, container, *index)
            .map(|pair| python_eq(arena, ctx, &pair.0, key))
            .unwrap_or(false)
    })
}

/// `Map_Add` (`library.py:176`): `a[0][key] = value`, in place; a null container loses the write.
fn map_add(arena: &mut Arena, ctx: &crate::vm::PrimsCtx, container: &Value, key: &Value, value: &Value) {
    let Value::List(id) = container else { return };
    if let Some(index) = map_entry_index(arena, ctx, container, key) {
        if let Some((_key, _old)) = map_pair(arena, container, index) {
            let pairs = arena.list(*id);
            if let Some(Value::List(pair_id)) = pairs.get(index) {
                let pair_id = *pair_id;
                if let Some(pair) = arena.list_mut(pair_id) {
                    if pair.len() == 2 {
                        pair[1] = value.clone();
                    }
                }
            }
        }
        return;
    }
    let pair = Value::List(arena.alloc_list(vec![key.clone(), value.clone()]));
    if let Some(list) = arena.list_mut(*id) { list.push(pair); }
}

fn map_length(arena: &Arena, container: &Value) -> i32 {
    match container {
        Value::List(id) => arena.list(*id).len() as i32,
        _ => 0,
    }
}

fn map_is_empty(arena: &Arena, container: &Value) -> bool {
    map_length(arena, container) == 0
}
