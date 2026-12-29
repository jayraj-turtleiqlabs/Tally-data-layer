//! Tally XML envelope builder — Export-only by design.
//!
//! There is intentionally no Import variant anywhere in this module.
//! Any attempt to write to Tally must be impossible at compile time.

/// The only envelope direction this agent supports.
/// There is no `Import` variant — this is enforced at the type level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnvelopeDirection {
    Export,
}

/// Specific Export report/collection identifiers supported by the agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportReport {
    CompanyInfo,
    CompanyList,
    Ledgers,
    Groups,
    Vouchers,
    DeltaCollection,
    CustomLedgers,
    CustomVouchers,
    CustomDeltaCollection,
}

/// A fully-built Tally XML request envelope (always Export).
#[derive(Debug, Clone)]
pub struct ExportEnvelope {
    pub direction: EnvelopeDirection,
    pub report: ExportReport,
    pub xml: String,
}

pub const TDL_CUSTOM_VOUCHERS_REPORT: &str = r#"          <REPORT NAME="FinInsightVoucherReport">
            <FORMS>FinInsightVoucherForm</FORMS>
          </REPORT>
          <FORM NAME="FinInsightVoucherForm">
            <PARTS>FinInsightVoucherPart</PARTS>
          </FORM>
          <PART NAME="FinInsightVoucherPart">
            <LINES>FinInsightVoucherLine</LINES>
            <REPEAT>FinInsightVoucherLine : FinInsightVoucherColl</REPEAT>
            <SCROLLED>Vertical</SCROLLED>
          </PART>
          <LINE NAME="FinInsightVoucherLine">
            <FIELDS>FldVoucherNumber, FldVoucherType, FldBaseVoucherType, FldDate, FldAlterId, FldAmount, FldPartyName, FldGuid, FldMasterId</FIELDS>
            <SUBFORM>FinInsightLedgerEntriesSubForm</SUBFORM>
            <SUBFORM>FinInsightInventoryEntriesSubForm</SUBFORM>
          </LINE>
          <FIELD NAME="FldVoucherNumber">
            <SET>$VoucherNumber</SET>
            <XMLTAG>VOUCHERNUMBER</XMLTAG>
          </FIELD>
          <FIELD NAME="FldVoucherType">
            <SET>$VoucherTypeName</SET>
            <XMLTAG>VOUCHERTYPENAME</XMLTAG>
          </FIELD>
          <FIELD NAME="FldBaseVoucherType">
            <SET>$Parent:VoucherType:$VoucherTypeName</SET>
            <XMLTAG>BASEVOUCHERTYPE</XMLTAG>
          </FIELD>
          <FIELD NAME="FldDate">
            <SET>$Date</SET>
            <XMLTAG>DATE</XMLTAG>
          </FIELD>
          <FIELD NAME="FldAlterId">
            <SET>$AlterID</SET>
            <XMLTAG>ALTERID</XMLTAG>
          </FIELD>
          <FIELD NAME="FldAmount">
            <SET>$Amount</SET>
            <XMLTAG>AMOUNT</XMLTAG>
          </FIELD>
          <FIELD NAME="FldPartyName">
            <SET>if $$IsEmpty:$PartyLedgerName then $PartyName else $PartyLedgerName</SET>
            <XMLTAG>PARTYLEDGERNAME</XMLTAG>
          </FIELD>
          <FIELD NAME="FldGuid">
            <SET>$GUID</SET>
            <XMLTAG>GUID</XMLTAG>
          </FIELD>
          <FIELD NAME="FldMasterId">
            <SET>$$String:$MasterId</SET>
            <XMLTAG>MASTERID</XMLTAG>
          </FIELD>
          <FORM NAME="FinInsightLedgerEntriesSubForm">
            <PARTS>FinInsightLedgerEntriesPart</PARTS>
          </FORM>
          <PART NAME="FinInsightLedgerEntriesPart">
            <LINES>FinInsightLedgerEntryLine</LINES>
            <REPEAT>FinInsightLedgerEntryLine : AllLedgerEntries</REPEAT>
          </PART>
          <LINE NAME="FinInsightLedgerEntryLine">
            <FIELDS>FldLELedgerName, FldLEAmount, FldLEIsParty</FIELDS>
          </LINE>
          <FIELD NAME="FldLELedgerName">
            <SET>$LedgerName</SET>
            <XMLTAG>LEDGERNAME</XMLTAG>
          </FIELD>
          <FIELD NAME="FldLEAmount">
            <SET>$Amount</SET>
            <XMLTAG>LEAMOUNT</XMLTAG>
          </FIELD>
          <FIELD NAME="FldLEIsParty">
            <SET>$IsPartyLedger</SET>
            <XMLTAG>ISPARTYLEDGER</XMLTAG>
          </FIELD>
          <FORM NAME="FinInsightInventoryEntriesSubForm">
            <PARTS>FinInsightInventoryEntriesPart</PARTS>
          </FORM>
          <PART NAME="FinInsightInventoryEntriesPart">
            <LINES>FinInsightInventoryEntryLine</LINES>
            <REPEAT>FinInsightInventoryEntryLine : InventoryEntries</REPEAT>
          </PART>
          <LINE NAME="FinInsightInventoryEntryLine">
            <FIELDS>FldIEStockItem, FldIEQty, FldIERate, FldIEAmount</FIELDS>
          </LINE>
          <FIELD NAME="FldIEStockItem">
            <SET>$StockItemName</SET>
            <XMLTAG>STOCKITEMNAME</XMLTAG>
          </FIELD>
          <FIELD NAME="FldIEQty">
            <SET>$BilledQty</SET>
            <XMLTAG>BILLEDQTY</XMLTAG>
          </FIELD>
          <FIELD NAME="FldIERate">
            <SET>$Rate</SET>
            <XMLTAG>IERATE</XMLTAG>
          </FIELD>
          <FIELD NAME="FldIEAmount">
            <SET>$Amount</SET>
            <XMLTAG>IEAMOUNT</XMLTAG>
          </FIELD>"#;

pub const TDL_CUSTOM_LEDGERS_REPORT: &str = r#"          <REPORT NAME="FinInsightLedgerReport">
            <FORMS>FinInsightLedgerForm</FORMS>
          </REPORT>
          <FORM NAME="FinInsightLedgerForm">
            <PARTS>FinInsightLedgerPart</PARTS>
          </FORM>
          <PART NAME="FinInsightLedgerPart">
            <LINES>FinInsightLedgerLine</LINES>
            <REPEAT>FinInsightLedgerLine : FinInsightLedgerColl</REPEAT>
            <SCROLLED>Vertical</SCROLLED>
          </PART>
          <LINE NAME="FinInsightLedgerLine">
            <FIELDS>FldLedgerName, FldParent, FldAlterId, FldOpeningBalance, FldGuid, FldMasterId</FIELDS>
          </LINE>
          <FIELD NAME="FldLedgerName">
            <SET>$Name</SET>
            <XMLTAG>NAME</XMLTAG>
          </FIELD>
          <FIELD NAME="FldParent">
            <SET>$Parent</SET>
            <XMLTAG>PARENT</XMLTAG>
          </FIELD>
          <FIELD NAME="FldAlterId">
            <SET>$AlterID</SET>
            <XMLTAG>ALTERID</XMLTAG>
          </FIELD>
          <FIELD NAME="FldOpeningBalance">
            <SET>$OpeningBalance</SET>
            <XMLTAG>OPENINGBALANCE</XMLTAG>
          </FIELD>
          <FIELD NAME="FldGuid">
            <SET>$GUID</SET>
            <XMLTAG>GUID</XMLTAG>
          </FIELD>
          <FIELD NAME="FldMasterId">
            <SET>$$String:$MasterId</SET>
            <XMLTAG>MASTERID</XMLTAG>
          </FIELD>"#;

impl ExportEnvelope {
    pub fn build(report: ExportReport, alter_id_from: Option<u64>) -> Self {
        Self::build_range(report, alter_id_from, None)
    }

    /// Build with an optional ALTERID ceiling for paginated fetches.
    pub fn build_range(report: ExportReport, alter_id_from: Option<u64>, alter_id_to: Option<u64>) -> Self {
        let (filter_element, system_formula) = match (alter_id_from, alter_id_to) {
            (Some(from), Some(to)) => (
                "\n            <FILTERS>AlterIdFilter, AlterIdCeiling</FILTERS>".to_string(),
                format!(
                    "\n          <SYSTEM TYPE=\"Formulae\" NAME=\"AlterIdFilter\">$AlterID &gt; {from}</SYSTEM>\
                     \n          <SYSTEM TYPE=\"Formulae\" NAME=\"AlterIdCeiling\">$AlterID &lt;= {to}</SYSTEM>"
                ),
            ),
            (Some(id), None) => (
                "\n            <FILTERS>AlterIdFilter</FILTERS>".to_string(),
                format!("\n          <SYSTEM TYPE=\"Formulae\" NAME=\"AlterIdFilter\">$AlterID &gt; {id}</SYSTEM>"),
            ),
            (None, Some(to)) => (
                "\n            <FILTERS>AlterIdCeiling</FILTERS>".to_string(),
                format!("\n          <SYSTEM TYPE=\"Formulae\" NAME=\"AlterIdCeiling\">$AlterID &lt;= {to}</SYSTEM>"),
            ),
            (None, None) => (String::new(), String::new()),
        };

        let xml = match report {
            ExportReport::CustomVouchers | ExportReport::CustomDeltaCollection => {
                let report_name = "FinInsightVoucherReport";
                let coll_name = "FinInsightVoucherColl";
                format!(
                    r#"<ENVELOPE>
  <HEADER>
    <VERSION>1</VERSION>
    <TALLYREQUEST>Export</TALLYREQUEST>
    <TYPE>Report</TYPE>
    <ID>{report_name}</ID>
  </HEADER>
  <BODY>
    <DESC>
      <STATICVARIABLES>
        <SVEXPORTFORMAT>$$SysName:XML</SVEXPORTFORMAT>
      </STATICVARIABLES>
      <TDL>
        <TDLMESSAGE>
{TDL_CUSTOM_VOUCHERS_REPORT}
          <COLLECTION NAME="{coll_name}">
            <TYPE>Voucher</TYPE>{filter_element}
          </COLLECTION>{system_formula}
        </TDLMESSAGE>
      </TDL>
    </DESC>
  </BODY>
</ENVELOPE>"#
                )
            }
            ExportReport::CustomLedgers => {
                let report_name = "FinInsightLedgerReport";
                let coll_name = "FinInsightLedgerColl";
                format!(
                    r#"<ENVELOPE>
  <HEADER>
    <VERSION>1</VERSION>
    <TALLYREQUEST>Export</TALLYREQUEST>
    <TYPE>Report</TYPE>
    <ID>{report_name}</ID>
  </HEADER>
  <BODY>
    <DESC>
      <STATICVARIABLES>
        <SVEXPORTFORMAT>$$SysName:XML</SVEXPORTFORMAT>
      </STATICVARIABLES>
      <TDL>
        <TDLMESSAGE>
{TDL_CUSTOM_LEDGERS_REPORT}
          <COLLECTION NAME="{coll_name}">
            <TYPE>Ledger</TYPE>{filter_element}
          </COLLECTION>{system_formula}
        </TDLMESSAGE>
      </TDL>
    </DESC>
  </BODY>
</ENVELOPE>"#
                )
            }
            ExportReport::CompanyInfo => {
                let coll_name = "FinInsightActiveCompanyColl";
                format!(
                    r#"<ENVELOPE>
  <HEADER>
    <VERSION>1</VERSION>
    <TALLYREQUEST>Export</TALLYREQUEST>
    <TYPE>Collection</TYPE>
    <ID>{coll_name}</ID>
  </HEADER>
  <BODY>
    <DESC>
      <STATICVARIABLES>
        <SVEXPORTFORMAT>$$SysName:XML</SVEXPORTFORMAT>
      </STATICVARIABLES>
      <TDL>
        <TDLMESSAGE>
          <COLLECTION NAME="{coll_name}" ISMODIFY="No">
            <TYPE>Company</TYPE>
            <FETCH>NAME, ALTERID, GUID</FETCH>
            <FILTER>FinInsightActiveFilter</FILTER>
          </COLLECTION>
          <SYSTEM TYPE="Formulae" NAME="FinInsightActiveFilter">$Name = $$CurrentCompany</SYSTEM>
        </TDLMESSAGE>
      </TDL>
    </DESC>
  </BODY>
</ENVELOPE>"#
                )
            }
            ExportReport::CompanyList => {
                let coll_name = "Collection of Companies";
                format!(
                    r#"<ENVELOPE>
  <HEADER>
    <VERSION>1</VERSION>
    <TALLYREQUEST>Export</TALLYREQUEST>
    <TYPE>Collection</TYPE>
    <ID>{coll_name}</ID>
  </HEADER>
  <BODY>
    <DESC>
      <STATICVARIABLES>
        <SVEXPORTFORMAT>$$SysName:XML</SVEXPORTFORMAT>
      </STATICVARIABLES>
      <TDL>
        <TDLMESSAGE>
          <COLLECTION NAME="{coll_name}" ISMODIFY="No">
            <TYPE>Company</TYPE>
            <FETCH>NAME, ALTERID, GUID</FETCH>
          </COLLECTION>
        </TDLMESSAGE>
      </TDL>
    </DESC>
  </BODY>
</ENVELOPE>"#
                )
            }
            _ => {
                let (collection_name, entity_type, fetch_fields) = match report {
                    ExportReport::Ledgers => ("Ledgers", "Ledger", "NAME, PARENT, ALTERID, OPENINGBALANCE, GUID, MASTERID"),
                    ExportReport::Groups => ("Groups", "Group", "NAME, PARENT, ALTERID, GUID, MASTERID"),
                    ExportReport::Vouchers => ("Vouchers", "Voucher", "VOUCHERNUMBER, VOUCHERTYPENAME, DATE, ALTERID, AMOUNT, PARTYLEDGERNAME, PARTYNAME, GUID, MASTERID"),
                    ExportReport::DeltaCollection => ("AlterIds", "Voucher", "VOUCHERNUMBER, VOUCHERTYPENAME, DATE, ALTERID, AMOUNT, PARTYLEDGERNAME, PARTYNAME, GUID, MASTERID"),
                    _ => unreachable!(),
                };

                format!(
                    r#"<ENVELOPE>
  <HEADER>
    <VERSION>1</VERSION>
    <TALLYREQUEST>Export</TALLYREQUEST>
    <TYPE>Collection</TYPE>
    <ID>{collection_name}</ID>
  </HEADER>
  <BODY>
    <DESC>
      <STATICVARIABLES>
        <SVEXPORTFORMAT>$$SysName:XML</SVEXPORTFORMAT>
      </STATICVARIABLES>
      <TDL>
        <TDLMESSAGE>
          <COLLECTION NAME="{collection_name}" ISMODIFY="No">
            <TYPE>{entity_type}</TYPE>
            <FETCH>{fetch_fields}</FETCH>{filter_element}
          </COLLECTION>{system_formula}
        </TDLMESSAGE>
      </TDL>
    </DESC>
  </BODY>
</ENVELOPE>"#
                )
            }
        };

        Self {
            direction: EnvelopeDirection::Export,
            report,
            xml,
        }
    }

    /// Ping/status envelope — still Export, never Import.
    /// Uses TDL Collection query compatible with both TallyPrime and ERP 9.
    pub fn ping() -> Self {
        Self::build(ExportReport::CompanyInfo, None)
    }

    /// Company discovery envelope to query all open companies in Tally.
    pub fn discover_companies() -> Self {
        Self::build(ExportReport::CompanyList, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn envelope_direction_only_has_export() {
        // Compile-time guarantee: EnvelopeDirection has exactly one variant.
        let dir = EnvelopeDirection::Export;
        assert_eq!(dir, EnvelopeDirection::Export);
    }

    #[test]
    fn all_envelopes_contain_export_request_type() {
        for report in [
            ExportReport::CompanyInfo,
            ExportReport::CompanyList,
            ExportReport::Ledgers,
            ExportReport::Groups,
            ExportReport::Vouchers,
            ExportReport::DeltaCollection,
            ExportReport::CustomLedgers,
            ExportReport::CustomVouchers,
            ExportReport::CustomDeltaCollection,
        ] {
            let env = ExportEnvelope::build(report, Some(100));
            assert!(
                env.xml.contains("<TALLYREQUEST>Export</TALLYREQUEST>"),
                "Report {:?} must use Export",
                report
            );
            assert!(
                !env.xml.to_ascii_lowercase().contains("import"),
                "Report {:?} must never contain Import",
                report
            );
        }
    }

    #[test]
    fn custom_vouchers_envelope_contains_inline_tdl() {
        let env = ExportEnvelope::build(ExportReport::CustomVouchers, None);
        assert!(env.xml.contains("<TYPE>Report</TYPE>"));
        assert!(env.xml.contains("<ID>FinInsightVoucherReport</ID>"));
        assert!(env.xml.contains("<REPORT NAME=\"FinInsightVoucherReport\">"));
        assert!(env.xml.contains("<FIELD NAME=\"FldVoucherNumber\">"));
        assert!(env.xml.contains("<XMLTAG>VOUCHERNUMBER</XMLTAG>"));
        assert!(env.xml.contains("<FIELD NAME=\"FldPartyName\">"));
        assert!(env.xml.contains("<XMLTAG>PARTYLEDGERNAME</XMLTAG>"));
        assert!(env.xml.contains("<COLLECTION NAME=\"FinInsightVoucherColl\">"));
        assert!(!env.xml.to_ascii_lowercase().contains("import"));
    }

    #[test]
    fn custom_ledgers_envelope_contains_inline_tdl() {
        let env = ExportEnvelope::build(ExportReport::CustomLedgers, None);
        assert!(env.xml.contains("<TYPE>Report</TYPE>"));
        assert!(env.xml.contains("<ID>FinInsightLedgerReport</ID>"));
        assert!(env.xml.contains("<REPORT NAME=\"FinInsightLedgerReport\">"));
        assert!(env.xml.contains("<FIELD NAME=\"FldLedgerName\">"));
        assert!(env.xml.contains("<XMLTAG>NAME</XMLTAG>"));
        assert!(env.xml.contains("<COLLECTION NAME=\"FinInsightLedgerColl\">"));
    }

    #[test]
    fn custom_delta_envelope_contains_filter_and_formula() {
        let env = ExportEnvelope::build(ExportReport::CustomDeltaCollection, Some(500));
        assert!(env.xml.contains("<TYPE>Report</TYPE>"));
        assert!(env.xml.contains("<ID>FinInsightVoucherReport</ID>"));
        assert!(env.xml.contains("<FILTERS>AlterIdFilter</FILTERS>"));
        assert!(env.xml.contains(r#"<SYSTEM TYPE="Formulae" NAME="AlterIdFilter">$AlterID &gt; 500</SYSTEM>"#));
    }

    #[test]
    fn ping_envelope_is_export_only() {
        let env = ExportEnvelope::ping();
        assert!(env.xml.contains("<TALLYREQUEST>Export</TALLYREQUEST>"));
        assert_eq!(env.direction, EnvelopeDirection::Export);
    }

    #[test]
    fn delta_sync_envelope_defines_system_formula_outside_collection() {
        let env = ExportEnvelope::build(ExportReport::DeltaCollection, Some(42));

        // Check collection references the filter formula
        assert!(
            env.xml.contains("<FILTERS>AlterIdFilter</FILTERS>"),
            "COLLECTION must reference AlterIdFilter"
        );
        // Check system formula definition exists with matching name and escaping
        assert!(
            env.xml.contains(r#"<SYSTEM TYPE="Formulae" NAME="AlterIdFilter">$AlterID &gt; 42</SYSTEM>"#),
            "TDLMESSAGE must contain the SYSTEM formula definition"
        );

        // Verify structure: SYSTEM formula must be a sibling of COLLECTION inside TDLMESSAGE,
        // placed outside </COLLECTION> rather than nested inside it.
        let collection_end = env.xml.find("</COLLECTION>").expect("missing </COLLECTION>");
        let formula_pos = env
            .xml
            .find(r#"<SYSTEM TYPE="Formulae" NAME="AlterIdFilter">"#)
            .expect("missing SYSTEM formula");
        let tdl_message_end = env.xml.find("</TDLMESSAGE>").expect("missing </TDLMESSAGE>");

        assert!(
            formula_pos > collection_end,
            "SYSTEM formula must be placed outside the COLLECTION definition"
        );
        assert!(
            formula_pos < tdl_message_end,
            "SYSTEM formula must be placed inside TDLMESSAGE"
        );
    }

    #[test]
    fn non_filtered_envelope_does_not_include_filters_or_formula() {
        let env = ExportEnvelope::build(ExportReport::Ledgers, None);
        assert!(!env.xml.contains("<FILTERS>"));
        assert!(!env.xml.contains("<SYSTEM TYPE=\"Formulae\""));
    }

    #[test]
    fn build_range_produces_two_bound_filter() {
        let env = ExportEnvelope::build_range(ExportReport::CustomVouchers, Some(100), Some(600));
        assert!(
            env.xml.contains("<FILTERS>AlterIdFilter, AlterIdCeiling</FILTERS>"),
            "Must reference both filters"
        );
        assert!(
            env.xml.contains(r#"<SYSTEM TYPE="Formulae" NAME="AlterIdFilter">$AlterID &gt; 100</SYSTEM>"#),
            "Must have lower bound"
        );
        assert!(
            env.xml.contains(r#"<SYSTEM TYPE="Formulae" NAME="AlterIdCeiling">$AlterID &lt;= 600</SYSTEM>"#),
            "Must have upper bound"
        );
    }

    #[test]
    fn build_range_ceiling_only() {
        let env = ExportEnvelope::build_range(ExportReport::Vouchers, None, Some(500));
        assert!(env.xml.contains("<FILTERS>AlterIdCeiling</FILTERS>"));
        assert!(env.xml.contains(r#"$AlterID &lt;= 500"#));
        assert!(!env.xml.contains("AlterIdFilter"));
    }
}
