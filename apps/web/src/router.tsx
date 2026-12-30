import { createRootRoute, createRoute, createRouter } from '@tanstack/react-router'
import { AppShell } from '@/components/app-shell'
import { DashboardPage } from '@/pages/dashboard'
import { ModulePage } from '@/pages/module-page'
const rootRoute=createRootRoute({component:AppShell})
const dashboardRoute=createRoute({getParentRoute:()=>rootRoute,path:'/',component:DashboardPage})
const assetsRoute=createRoute({getParentRoute:()=>rootRoute,path:'/assets',component:()=> <ModulePage title="Asset register" description="Register, classify and manage the organization's fixed assets." columns={['Asset code','Description','Category','Location','Status','Custodian']}/>})
const categoriesRoute=createRoute({getParentRoute:()=>rootRoute,path:'/categories',component:()=> <ModulePage title="Asset categories" description="Maintain asset classes, accounting defaults and depreciation policies." columns={['Category code','Category name','Useful life','Depreciation method','Asset count']}/>})
const locationsRoute=createRoute({getParentRoute:()=>rootRoute,path:'/locations',component:()=> <ModulePage title="Locations & branches" description="Manage organizational branches and physical asset locations." columns={['Branch code','Branch name','Parent branch','Manager','Asset count']}/>})
const depreciationRoute=createRoute({getParentRoute:()=>rootRoute,path:'/depreciation',component:()=> <ModulePage title="Depreciation" description="Review depreciation schedules, calculate periodic charges and control posting." columns={['Run number','Period','Assets','Depreciation amount','Status']}/>})
const valuationRoute=createRoute({getParentRoute:()=>rootRoute,path:'/reports/valuation',component:()=> <ModulePage title="Asset valuation" description="As-of-date valuation, cost, accumulated depreciation and net book value." columns={['As of date','Branch','Category','Currency','Original cost','Accumulated depreciation','NBV']}/>})
const accountingRoute=createRoute({getParentRoute:()=>rootRoute,path:'/accounting',component:()=> <ModulePage title="Journal integration" description="Review accounting events and controlled general-ledger posting." columns={['Journal reference','Posting date','Source','Debit','Credit','Status']}/>})
const inventoryRoute=createRoute({getParentRoute:()=>rootRoute,path:'/inventory',component:()=> <ModulePage title="Inventory & audits" description="Plan physical verification campaigns and reconcile asset records." columns={['Campaign','Branch','Scheduled date','Assets expected','Progress','Status']}/>})
const custodyRoute=createRoute({getParentRoute:()=>rootRoute,path:'/custody',component:()=> <ModulePage title="Custody" description="Track employee assignments, transfers and asset acknowledgements." columns={['Asset','Custodian','Assigned date','Branch','Acknowledgement']}/>})
const vendorsRoute=createRoute({getParentRoute:()=>rootRoute,path:'/vendors',component:()=> <ModulePage title="Vendors" description="Maintain suppliers and acquisition counterparties." columns={['Vendor code','Vendor name','Contact','Phone','Status']}/>})
const usersRoute=createRoute({getParentRoute:()=>rootRoute,path:'/admin/users',component:()=> <ModulePage title="Users & roles" description="Manage user access, role assignments and branch grants." columns={['User','Email','Role','Branch grants','Status']}/>})
const settingsRoute=createRoute({getParentRoute:()=>rootRoute,path:'/settings',component:()=> <ModulePage title="Settings" description="Configure workspace preferences and application defaults." columns={['Setting','Value','Scope','Updated']}/>})
const routeTree=rootRoute.addChildren([dashboardRoute,assetsRoute,categoriesRoute,locationsRoute,depreciationRoute,valuationRoute,accountingRoute,inventoryRoute,custodyRoute,vendorsRoute,usersRoute,settingsRoute])
export const router=createRouter({routeTree,defaultPreload:'intent'})
declare module '@tanstack/react-router' { interface Register { router: typeof router } }
